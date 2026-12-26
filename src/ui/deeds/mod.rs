//! What Spotlight can do and not only find: which actions there are, what they are called, which two letters stand for
//! each, and what they need to know. Doing them is up to `win/deeds.rs`.
//!
//! The look is that of scenes 58 to 72 of the description: "Send Email" and "Quick Keys" of macOS 26.

pub mod form;
pub mod tiles;
pub mod when;

use std::path::PathBuf;

use super::find::{Name, Query, fold, other_layout};
use super::{is_russian, t};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Deed {
    /// A letter, which is only opened in the mail program and never sent.
    Mail,
    Reminder,
    Timer,
    Note,
    Folder,
    /// A page of the settings of Windows.
    Page,
    Shot,
    Sound,
    Dark,
    Quiet,
    Lock,
    Sleep,
    Restart,
    ShutDown,
    Bin,
}

/// What an action comes to once everything about it is known.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    Mail { to: String, subject: String, text: String },
    /// In so many seconds.
    Remind { text: String, wait: u32 },
    Timer { wait: u32 },
    Note { text: String, folder: PathBuf },
    Folder { name: String, folder: PathBuf },
    Page(&'static str),
    Shot,
    /// Whether there is to be any sound.
    Sound(bool),
    Dark(bool),
    /// Whether notifications are held back.
    Quiet(bool),
    Lock,
    Sleep,
    Restart,
    ShutDown,
    EmptyBin,
    /// A command line that the user has written as one.
    Run(String),
}

/// What the names of some actions depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// `None` when there is nothing that could be heard, or Windows does not say.
    pub loud: Option<bool>,
    pub dark: bool,
    pub quiet: Option<bool>,
    /// Seconds since midnight.
    pub now: u32,
}

/// Before this a command line is one, and no search.
const LINE: char = '>';

/// The command line in what was typed, if it is one.
pub fn command_line(typed: &str) -> Option<&str> {
    typed.trim().strip_prefix(LINE).map(str::trim).filter(|l| !l.is_empty())
}

impl Deed {
    pub const ALL: [Deed; 15] = [
        Deed::Mail, Deed::Reminder, Deed::Timer, Deed::Note, Deed::Folder, Deed::Page, Deed::Shot, Deed::Sound, Deed::Dark, Deed::Quiet, Deed::Lock, Deed::Sleep, Deed::Restart, Deed::ShutDown, Deed::Bin,
    ];

    /// Those that this computer can do now.
    pub fn is_there(self, s: &State) -> bool {
        match self {
            Deed::Sound => s.loud.is_some(),
            Deed::Quiet => s.quiet.is_some(),
            _ => true,
        }
    }

    /// Whether it turns something round that is on or off.
    pub fn turns(self) -> bool {
        matches!(self, Deed::Sound | Deed::Dark | Deed::Quiet)
    }

    /// The name with its two letters, each in Russian and in English. What turns something round is named after the
    /// state it leads to: the first pair is for what is on now, the second for what is off.
    fn names(self) -> [[(&'static str, &'static str); 2]; 2] {
        let one = |ru, en| [[ru, en], [ru, en]];
        match self {
            Deed::Mail => one(("Написать письмо", "нп"), ("Send Email", "se")),
            Deed::Reminder => one(("Добавить напоминание", "дн"), ("Add Reminder", "ar")),
            Deed::Timer => one(("Поставить таймер", "пт"), ("Set Timer", "st")),
            Deed::Note => one(("Создать заметку", "сз"), ("Create Note", "cn")),
            Deed::Folder => one(("Создать папку", "сп"), ("Create Folder", "cf")),
            Deed::Page => one(("Открыть настройки", "он"), ("Open Settings", "os")),
            Deed::Shot => one(("Сделать снимок экрана", "сэ"), ("Take Screenshot", "ts")),
            Deed::Sound => [[("Выключить звук", "вз"), ("Mute Sound", "ms")], [("Включить звук", "вз"), ("Unmute Sound", "ms")]],
            Deed::Dark => [[("Включить светлое оформление", "вс"), ("Turn On Light Appearance", "la")], [("Включить темное оформление", "вт"), ("Turn On Dark Appearance", "da")]],
            Deed::Quiet => [[("Выключить «Не беспокоить»", "нб"), ("Turn Off Do Not Disturb", "dn")], [("Включить «Не беспокоить»", "нб"), ("Turn On Do Not Disturb", "dn")]],
            Deed::Lock => one(("Заблокировать экран", "зэ"), ("Lock Screen", "ls")),
            Deed::Sleep => one(("Перевести в режим сна", "рс"), ("Go to Sleep", "gs")),
            Deed::Restart => one(("Перезагрузить компьютер", "пк"), ("Restart Computer", "rc")),
            Deed::ShutDown => one(("Завершить работу", "зр"), ("Shut Down", "sd")),
            Deed::Bin => one(("Очистить Корзину", "ок"), ("Empty Trash", "et")),
        }
    }

    fn named(self, s: &State) -> (&'static str, &'static str) {
        let on = match self {
            Deed::Sound => s.loud == Some(true),
            Deed::Dark => s.dark,
            Deed::Quiet => s.quiet == Some(true),
            _ => true,
        };
        self.names()[!on as usize][!is_russian() as usize]
    }

    pub fn name(self, s: &State) -> &'static str {
        self.named(s).0
    }

    /// The two letters that stand for it.
    pub fn key(self, s: &State) -> &'static str {
        self.named(s).1
    }

    /// What it goes to, for the second line of its row.
    pub fn note(self) -> &'static str {
        match self {
            Deed::Mail => t("Откроется в программе почты", "Opens in your mail program"),
            Deed::Reminder | Deed::Timer => t("Пока Orchard работает", "While Orchard runs"),
            Deed::Note => t("Текстовый файл", "Text file"),
            Deed::Folder => "Finder",
            Deed::Page => t("Настройки Windows", "Windows Settings"),
            Deed::Shot => t("Ножницы Windows", "Snipping Tool"),
            Deed::Sound => t("Звук", "Sound"),
            Deed::Dark => t("Оформление Windows", "Windows appearance"),
            Deed::Quiet => t("Уведомления Windows", "Windows notifications"),
            Deed::Lock | Deed::Sleep => "Windows",
            Deed::Restart | Deed::ShutDown | Deed::Bin => t("Сначала спросит", "Asks first"),
        }
    }

    /// Other words for it, in both languages.
    fn also(self) -> &'static [&'static str] {
        match self {
            Deed::Mail => &["письмо почта", "отправить письмо", "mail", "email", "compose message"],
            Deed::Reminder => &["напомнить", "remind me"],
            Deed::Timer => &["таймер", "засечь время", "countdown"],
            Deed::Note => &["заметка", "записать", "new note"],
            Deed::Folder => &["папка", "новая папка", "new folder"],
            Deed::Page => &["параметры", "settings page"],
            Deed::Shot => &["снимок экрана", "скриншот", "ножницы", "screen shot", "capture"],
            Deed::Sound => &["звук", "без звука", "sound", "volume"],
            Deed::Dark => &["темная тема", "светлая тема", "оформление", "dark mode", "light mode", "theme"],
            Deed::Quiet => &["не беспокоить", "уведомления", "do not disturb", "focus"],
            Deed::Lock => &["блокировка", "lock"],
            Deed::Sleep => &["сон", "спящий режим", "sleep"],
            Deed::Restart => &["перезагрузка", "reboot"],
            Deed::ShutDown => &["выключить компьютер", "выключение", "power off"],
            Deed::Bin => &["корзина", "empty recycle bin", "bin"],
        }
    }

    /// Everything it is looked for as.
    pub fn index() -> Vec<(Deed, Vec<Name>)> {
        let all = |d: Deed| d.names().into_iter().flatten().map(|n| n.0).chain(d.also().iter().copied()).map(Name::new).collect();
        Deed::ALL.map(|d| (d, all(d))).into()
    }

    /// Whether these are its two letters, also with the other keyboard layout.
    pub fn is_meant(self, typed: &str, s: &State) -> bool {
        let typed = fold(typed.trim());
        typed.chars().count() == 2 && (typed == self.key(s) || fold(&other_layout(&typed)) == self.key(s))
    }

    /// What it does when it needs to know nothing.
    pub fn task(self, s: &State) -> Option<Task> {
        Some(match self {
            Deed::Shot => Task::Shot,
            Deed::Sound => Task::Sound(!s.loud?),
            Deed::Dark => Task::Dark(!s.dark),
            Deed::Quiet => Task::Quiet(!s.quiet?),
            Deed::Lock => Task::Lock,
            Deed::Sleep => Task::Sleep,
            Deed::Restart => Task::Restart,
            Deed::ShutDown => Task::ShutDown,
            Deed::Bin => Task::EmptyBin,
            Deed::Mail | Deed::Reminder | Deed::Timer | Deed::Note | Deed::Folder | Deed::Page => return None,
        })
    }
}

/// How well one of its names fits.
pub fn fit(query: &Query, names: &[Name]) -> Option<u8> {
    names.iter().filter_map(|n| query.fit(n)).max()
}

/// Everything longer than this Windows does not hand over to a mail program.
pub const LETTER: usize = 2000;

/// The address under which a mail program opens a letter that is ready to be sent. Whatever was typed only ever becomes
/// the text of one of its three parts.
pub fn mailto(to: &str, subject: &str, text: &str) -> String {
    let clean = |s: &str, keep: &[u8]| s.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep.contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    // People separate addresses with semicolons, too.
    let to = to.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(|a| clean(a, b"@+")).collect::<Vec<_>>().join(",");
    let parts: Vec<String> = [("subject", subject), ("body", text)].iter().filter(|p| !p.1.trim().is_empty()).map(|p| format!("{}={}", p.0, clean(p.1, b""))).collect();
    format!("mailto:{to}{}{}", if parts.is_empty() { "" } else { "?" }, parts.join("&"))
}

/// The name of a file for a note: its first words, without what no name may have.
pub fn title_of(note: &str) -> String {
    let clean: String = note.trim().chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let mut title = String::new();
    for w in clean.split_whitespace() {
        if !title.is_empty() && title.chars().count() + w.chars().count() > 40 {
            break;
        }
        title += if title.is_empty() { "" } else { " " };
        title.extend(w.chars().take(40));
    }
    // Windows leaves points and spaces at the end of a name out, and keeps some names for itself.
    let title = title.trim_end_matches(['.', ' ']).to_string();
    let taken = ["con", "prn", "aux", "nul"].contains(&title.to_lowercase().split('.').next().unwrap_or("")) || title.len() == 4 && ["com", "lpt"].iter().any(|p| title.to_lowercase().starts_with(p)) && title.ends_with(|c: char| c.is_ascii_digit());
    if title.is_empty() || taken { t("Заметка", "Note").into() } else { title }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: State = State { loud: Some(true), dark: false, quiet: Some(false), now: 0 };

    #[test]
    fn two_letters_stand_for_one_action_only() {
        for s in [DAY, State { loud: Some(false), dark: true, quiet: Some(true), now: 0 }] {
            for d in Deed::ALL {
                for language in 0..2 {
                    for names in d.names() {
                        let key = names[language].1;
                        assert_eq!(key.chars().count(), 2);
                        let same = Deed::ALL.iter().filter(|o| o.names().iter().any(|n| n[language].1 == key)).count();
                        assert_eq!(same, 1, "{key}");
                    }
                }
                assert!(d.is_meant(d.key(&s), &s) && d.is_meant(&other_layout(d.key(&s)).to_uppercase(), &s), "{d:?}");
            }
        }
        assert!(!Deed::Mail.is_meant("н", &DAY) && !Deed::Mail.is_meant("нпр", &DAY));
    }

    #[test]
    fn the_name_says_what_will_be() {
        let loud = |l| State { loud: Some(l), ..DAY };
        assert_eq!((Deed::Sound.name(&loud(true)), Deed::Sound.name(&loud(false))), ("Выключить звук", "Включить звук"));
        assert_eq!((Deed::Sound.task(&loud(true)), Deed::Sound.task(&loud(false))), (Some(Task::Sound(false)), Some(Task::Sound(true))));
        assert_eq!((Deed::Dark.name(&DAY), Deed::Dark.task(&DAY)), ("Включить темное оформление", Some(Task::Dark(true))));
        assert!(!Deed::Sound.is_there(&State::default()) && !Deed::Quiet.is_there(&State::default()) && Deed::Dark.is_there(&State::default()));
        // What needs to know something does nothing by itself.
        assert!(Deed::ALL.iter().all(|d| d.task(&DAY).is_some() != form::has(*d)));
    }

    #[test]
    fn an_action_is_found_by_any_of_its_words() {
        let index = Deed::index();
        let best = |typed: &str| {
            let q = Query::new(typed);
            index.iter().filter_map(|(d, n)| Some((fit(&q, n)?, *d))).max_by_key(|f| f.0).map(|f| f.1)
        };
        for (typed, deed) in [("письмо", Deed::Mail), ("send email", Deed::Mail), ("напом", Deed::Reminder), ("таймер", Deed::Timer), ("скриншот", Deed::Shot), ("темная", Deed::Dark), ("lock", Deed::Lock), ("nfqvth", Deed::Timer), ("корзину", Deed::Bin)] {
            assert_eq!(best(typed), Some(deed), "{typed}");
        }
        assert_eq!(best("абракадабра"), None);
    }

    #[test]
    fn a_letter_never_says_more_than_was_written() {
        assert_eq!(mailto("anna@example.com", "", ""), "mailto:anna@example.com");
        assert_eq!(mailto("a@b.c; d+e@f.g ,", "Hi & bye", "1+1=2?\nyes"), "mailto:a@b.c,d+e@f.g?subject=Hi%20%26%20bye&body=1%2B1%3D2%3F%0Ayes");
        assert_eq!(mailto("Анна", "", ""), "mailto:%D0%90%D0%BD%D0%BD%D0%B0");
        // Nothing can add another part, such as a file, or another program.
        let evil = mailto("x@y.z?attach=c:\\a.txt&bcc=q@w.e", "\" & calc", "%00#");
        assert_eq!(evil.matches(['?', '&', '#', '"', '\\', ' ']).count(), 2, "{evil}");
        assert!(!evil.contains("attach=") && !evil.contains("bcc="));
    }

    #[test]
    fn a_note_gets_a_name_that_windows_takes() {
        assert_eq!(title_of("Купить молоко"), "Купить молоко");
        assert_eq!(title_of("a/b: c?*..."), "a b c");
        assert_eq!((title_of("..."), title_of("con"), title_of("COM1"), title_of("  ")), ("Заметка".into(), "Заметка".into(), "Заметка".into(), "Заметка".into()));
        assert!(title_of(&"слово ".repeat(50)).chars().count() <= 41 && title_of(&"ы".repeat(300)).chars().count() == 40);
    }

    #[test]
    fn only_what_is_written_as_a_command_line_is_one() {
        assert_eq!(command_line("> ipconfig /all "), Some("ipconfig /all"));
        assert_eq!((command_line("ipconfig"), command_line(">"), command_line("5 > 3")), (None, None, None));
    }
}
