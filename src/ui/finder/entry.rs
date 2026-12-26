//! A file or a folder as the finder shows it, and the orders they can stand in.

use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::Arc;

use crate::ui::sign::Sign;
use crate::ui::t;

/// Local time to the minute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl Stamp {
    fn day_number(&self) -> i64 {
        // Days since 1 March of year 0, by the calendar in use today.
        let (y, m) = (self.year as i64 - i64::from(self.month <= 2), (self.month as i64 + 9) % 12);
        y * 365 + y / 4 - y / 100 + y / 400 + (m * 306 + 5) / 10 + self.day as i64
    }

    /// "Сегодня, 1:08", "Вчера, 7:35", "24 дек. 2026 г., 17:05".
    pub fn text(&self, today: Stamp) -> String {
        if self.year == 0 {
            return "—".into();
        }
        const RU: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];
        const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let russian = t("ru", "en") == "ru";
        let month = (self.month.clamp(1, 12) - 1) as usize;
        let day = match today.day_number() - self.day_number() {
            0 => t("Сегодня", "Today").to_string(),
            1 => t("Вчера", "Yesterday").to_string(),
            _ if russian => format!("{} {} {} г.", self.day, RU[month], self.year),
            _ => format!("{} {}, {}", EN[month], self.day, self.year),
        };
        if russian {
            return format!("{day}, {}:{:02}", self.hour, self.minute);
        }
        let hour = if self.hour.is_multiple_of(12) { 12 } else { self.hour % 12 };
        format!("{day} at {hour}:{:02} {}", self.minute, if self.hour < 12 { "AM" } else { "PM" })
    }
}

/// The size of a file in the units of the Mac, where a kilobyte has a thousand bytes.
pub fn size_text(bytes: u64) -> String {
    let point = |s: String| if t("ru", "en") == "ru" { s.replace('.', ",") } else { s };
    match bytes {
        0 => t("Ноль байт", "Zero bytes").into(),
        1..1000 => format!("{bytes} {}", t("байт", "bytes")),
        1000..1_000_000 => format!("{} {}", (bytes + 500) / 1000, t("КБ", "KB")),
        1_000_000..1_000_000_000 => point(format!("{:.1} {}", bytes as f64 / 1e6, t("МБ", "MB"))),
        1_000_000_000..1_000_000_000_000 => point(format!("{:.2} {}", bytes as f64 / 1e9, t("ГБ", "GB"))),
        _ => point(format!("{:.2} {}", bytes as f64 / 1e12, t("ТБ", "TB"))),
    }
}

/// Which picture stands for a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// A folder, with a sign on it if it is a well-known one.
    Folder(Option<Sign>),
    /// The same folder with its front leaning forward, by as many steps.
    Opening(Option<Sign>, u8),
    /// A disk.
    Disk,
    /// All files with this ending look the same.
    Kind(Arc<str>),
    /// This one has its own: a program, a shortcut or a picture.
    Own(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// The name on the disk, and the one that is shown: Windows translates those of a few folders.
    pub name: String,
    pub label: String,
    pub folder: bool,
    pub hidden: bool,
    pub size: u64,
    /// When it was changed, once to compare and once to read.
    pub changed: u64,
    /// From the directory entry, without opening the file.
    pub created: u64,
    pub stamp: Stamp,
    pub kind: Arc<str>,
    pub icon: Icon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Kind,
    Changed,
    Size,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Name, Sort::Kind, Sort::Changed, Sort::Size];

    pub fn title(self) -> &'static str {
        match self {
            Sort::Name => t("Имя", "Name"),
            Sort::Kind => t("Тип", "Kind"),
            Sort::Changed => t("Дата изменения", "Date Modified"),
            Sort::Size => t("Размер", "Size"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub by: Sort,
    /// The other way round.
    pub back: bool,
    pub folders_first: bool,
    pub hidden: bool,
}

impl Default for Order {
    fn default() -> Self {
        Order { by: Sort::Name, back: false, folders_first: false, hidden: false }
    }
}

impl Order {
    /// Leaves out what is hidden and puts the rest in order.
    pub fn arrange(self, mut all: Vec<Entry>) -> Vec<Entry> {
        if !self.hidden {
            all.retain(|e| !e.hidden);
        }
        // The names are made ready once: comparing asks for each of them many times.
        let mut keyed: Vec<(Vec<Part>, Entry)> = all.into_iter().map(|e| (parts(&e.label), e)).collect();
        keyed.sort_by(|(ka, a), (kb, b)| {
            let main = match self.by {
                Sort::Name => Ordering::Equal,
                Sort::Kind => b.folder.cmp(&a.folder).then_with(|| a.kind.cmp(&b.kind)),
                // The newest and the largest come first.
                Sort::Changed => b.changed.cmp(&a.changed),
                Sort::Size => a.folder.cmp(&b.folder).then_with(|| b.size.cmp(&a.size)),
            };
            let main = main.then_with(|| ka.cmp(kb)).then_with(|| a.name.cmp(&b.name));
            let main = if self.back { main.reverse() } else { main };
            if self.folders_first { b.folder.cmp(&a.folder).then(main) } else { main }
        });
        keyed.into_iter().map(|k| k.1).collect()
    }
}

/// A piece of a name: numbers count as numbers, so that "Глава 2" stands before "Глава 10".
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Number(u128),
    Letter(char),
}

pub fn parts(name: &str) -> Vec<Part> {
    let mut out = Vec::with_capacity(name.len());
    let mut number: Option<u128> = None;
    for c in name.chars() {
        if let Some(d) = c.to_digit(10) {
            number = Some(number.unwrap_or(0).saturating_mul(10).saturating_add(d as u128));
            continue;
        }
        out.extend(number.take().map(Part::Number));
        out.extend(c.to_lowercase().map(|c| Part::Letter(if c == 'ё' { 'е' } else { c })));
    }
    out.extend(number.map(Part::Number));
    out
}

/// Where the ending of a name begins, or its length when it has none. ".gitignore" is all name.
pub fn stem_len(name: &str) -> usize {
    name.rfind('.').filter(|i| *i > 0 && *i + 1 < name.len()).unwrap_or(name.len())
}

/// Whether a name contains what was typed into the search field.
pub fn found(name: &str, typed: &str) -> bool {
    let plain = |s: &str| s.to_lowercase().replace('ё', "е");
    let name = plain(name);
    plain(typed).split_whitespace().all(|w| name.contains(w))
}

/// "3 объекта", "5 объектов".
pub fn items_text(n: usize) -> String {
    if t("ru", "en") == "en" {
        return format!("{n} {}", if n == 1 { "Item" } else { "Items" });
    }
    let word = match (n % 100, n % 10) {
        (11..=14, _) => "объектов",
        (_, 1) => "объект",
        (_, 2..=4) => "объекта",
        _ => "объектов",
    };
    format!("{n} {word}")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(folder: &str, name: &str, size: u64) -> Entry {
        let is_folder = !name.contains('.');
        let ending = name.rsplit_once('.').map_or("", |e| e.1);
        Entry {
            path: PathBuf::from(folder).join(name),
            name: name.into(),
            label: name.into(),
            folder: is_folder,
            hidden: name.starts_with('.'),
            size,
            created: size,
            changed: size,
            stamp: Stamp { year: 2026, month: 12, day: 24, hour: 7, minute: 35 },
            kind: if is_folder { "Папка".into() } else { format!("Файл {ending}").into() },
            icon: if is_folder { Icon::Folder(None) } else { Icon::Kind(ending.into()) },
        }
    }

    fn names(o: Order, all: &[&str]) -> Vec<String> {
        o.arrange(all.iter().enumerate().map(|(i, n)| entry("C:\\", n, i as u64)).collect()).into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn numbers_in_names_count_and_letters_do_not_shout() {
        let o = Order::default();
        assert_eq!(names(o, &["Глава 10.txt", "глава 2.txt", "Ёлка", "Альбом", "Жук", ".git"]), ["Альбом", "глава 2.txt", "Глава 10.txt", "Ёлка", "Жук"]);
        assert_eq!(names(Order { back: true, hidden: true, ..o }, &["а.txt", "б.txt", ".git"]), ["б.txt", "а.txt", ".git"]);
        assert_eq!(names(Order { folders_first: true, ..o }, &["а.txt", "я"]), ["я", "а.txt"]);
    }

    #[test]
    fn the_newest_and_the_largest_come_first() {
        for by in [Sort::Changed, Sort::Size] {
            assert_eq!(names(Order { by, ..Order::default() }, &["a.txt", "b.txt", "c.txt"]), ["c.txt", "b.txt", "a.txt"]);
        }
    }

    #[test]
    fn dates_and_sizes_read_like_the_macs() {
        let s = Stamp { year: 2026, month: 12, day: 24, hour: 7, minute: 35 };
        assert_eq!(s.text(Stamp { day: 24, ..s }), "Сегодня, 7:35");
        assert_eq!(s.text(Stamp { day: 25, ..s }), "Вчера, 7:35");
        assert_eq!(Stamp { year: 2025, day: 31, ..s }.text(Stamp { year: 2026, month: 1, day: 1, ..s }), "Вчера, 7:35");
        assert_eq!(Stamp { month: 3, ..s }.text(s), "24 мар. 2026 г., 7:35");
        let sizes = [0, 28, 598, 3100, 69_000, 1_250_000, 130_620_000_000].map(size_text);
        assert_eq!(sizes, ["Ноль байт", "28 байт", "598 байт", "3 КБ", "69 КБ", "1,2 МБ", "130,62 ГБ"]);
        assert_eq!([1, 3, 11, 25].map(items_text), ["1 объект", "3 объекта", "11 объектов", "25 объектов"]);
    }

    #[test]
    fn the_ending_begins_at_the_last_dot() {
        assert_eq!([stem_len("draft.txt"), stem_len(".gitignore"), stem_len("Отчёт"), stem_len("a.tar.gz")], [5, 10, 10, 5]);
        assert!(found("Отчёт за Декабрь.docx", "декабрь отчет") && !found("Отчёт", "план"));
    }
}
