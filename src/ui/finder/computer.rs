//! This PC is a navigation target, never a directory. Drive letters are kept
//! separately from file entries so file operations cannot select a volume.

use super::*;

pub const COMPUTER: &str = "shell:MyComputerFolder";

pub fn computer_name() -> &'static str {
    t("Мой компьютер", "This PC")
}

pub fn computer_address(text: &str) -> bool {
    matches!(text.trim().trim_matches('"').to_lowercase().as_str(),
        "мой компьютер" | "этот компьютер" | "this pc" | "my computer" | "shell:mycomputerfolder"
        | "::{20d04fe0-3aea-1069-a2d8-08002b30309d}")
}

pub(super) fn root(path: &Path) -> bool {
    matches!(path.as_os_str().as_encoded_bytes(), [letter, b':', b'\\' | b'/'] if letter.is_ascii_alphabetic())
}

impl Place {
    pub fn computer() -> Place {
        Place { path: COMPUTER.into(), label: computer_name().into(), sign: Sign::Computer, location: true }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriveKind {
    #[default]
    Other,
    Local,
    Removable,
    Network,
    Optical,
    Ram,
}

impl DriveKind {
    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Other => t("Диск", "Drive"),
            Self::Local => t("Локальный диск", "Local disk"),
            Self::Removable => t("Съёмный диск", "Removable drive"),
            Self::Network => t("Сетевой диск", "Network drive"),
            Self::Optical => t("Оптический привод", "Optical drive"),
            Self::Ram => t("RAM-диск", "RAM disk"),
        }
    }

    pub(super) fn sign(self) -> Sign {
        match self {
            Self::Removable => Sign::Stick,
            Self::Network => Sign::Cloud,
            Self::Optical => Sign::Optical,
            _ => Sign::Drive,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    #[default]
    Reading,
    Ready { free: u64, total: u64 },
    /// A valid volume whose provider does not expose a capacity.
    Unknown,
    Empty,
    Denied,
    Offline,
    Slow,
}

impl Space {
    pub fn measured(free: u64, total: u64) -> Self {
        if total == 0 { Self::Unknown } else { Self::Ready { free: free.min(total), total } }
    }

    pub(super) fn accessible(self) -> bool {
        matches!(self, Self::Ready { .. } | Self::Unknown)
    }

    pub(super) fn used(self) -> Option<f64> {
        match self {
            Self::Ready { free, total } if total > 0 => Some(total.saturating_sub(free) as f64 / total as f64),
            _ => None,
        }
    }

    /// Avoid rounding a nearly full disk to "100 %" if it still has
    /// free space. Keep the 90 % warning and the numeric label in sync.
    pub(super) fn percentage(self) -> String {
        let Self::Ready { free, total } = self else { return String::new() };
        if total == 0 { return String::new(); }
        let used = total.saturating_sub(free) as u128 * 100;
        let rounded = (used + total as u128 / 2) / total as u128;
        match rounded {
            0 if used > 0 => "< 1 %".into(),
            90 if used < 90 * total as u128 => "< 90 %".into(),
            100 if free > 0 => "> 99 %".into(),
            n => format!("{n} %"),
        }
    }

    pub(super) fn caption(self) -> String {
        match self {
            Self::Reading => t("Получение данных…", "Checking drive…"),
            Self::Ready { free, total } if total > 0 => {
                return format!("{} {} {}", capacity(free.min(total)), t("свободно из", "free of"), capacity(total));
            }
            Self::Ready { .. } | Self::Unknown => t("Объём неизвестен", "Capacity unknown"),
            Self::Empty => t("Нет носителя", "No media"),
            Self::Denied => t("Нет доступа", "Access denied"),
            Self::Offline => t("Диск недоступен", "Drive unavailable"),
            Self::Slow => t("Диск не отвечает", "Drive not responding"),
        }.into()
    }
}

/// Windows reports volume capacities in binary multiples. Use the same
/// numbers in the drive overview and in the folder status bar.
pub(super) fn capacity(bytes: u64) -> String {
    let labels = [t("Б", "B"), t("КБ", "KB"), t("МБ", "MB"), t("ГБ", "GB"), t("ТБ", "TB"), t("ПБ", "PB"), t("ЭБ", "EB")];
    let mut unit = 0;
    let mut n = bytes as f64;
    while n >= 1024.0 && unit < labels.len() - 1 {
        unit += 1;
        n /= 1024.0;
    }
    let digits = if unit == 0 { 0 } else if n < 10.0 { 2 } else { 1 };
    let value = format!("{n:.digits$}");
    let value = if value.contains('.') { value.trim_end_matches('0').trim_end_matches('.') } else { &value };
    let value = if t("ru", "en") == "ru" { value.replace('.', ",") } else { value.to_string() };
    format!("{value} {}", labels[unit])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    path: PathBuf,
    pub kind: DriveKind,
    pub label: String,
    pub filesystem: String,
    pub space: Space,
}

impl Drive {
    pub fn new(letter: char, kind: DriveKind, label: &str, filesystem: &str, space: Space) -> Self {
        assert!(letter.is_ascii_alphabetic());
        let path = PathBuf::from(format!("{}:\\", letter.to_ascii_uppercase()));
        Self { path, kind, label: label.trim().into(), filesystem: filesystem.trim().into(), space }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn letter(&self) -> char {
        self.path.as_os_str().as_encoded_bytes()[0] as char
    }

    pub(super) fn name(&self) -> &str {
        if self.label.is_empty() { self.kind.description() } else { &self.label }
    }

    pub fn place(&self) -> Place {
        // Put the letter first in the narrow sidebar when the label would hide it.
        let name = if self.label.is_empty() { t("Диск", "Drive") } else { &self.label };
        let letter = self.letter();
        let label = if name.chars().count() > 10 { format!("{letter}:  {name}") } else { format!("{name} ({letter}:)") };
        Place { path: self.path.clone(), label, sign: self.kind.sign(), location: true }
    }
}

pub(super) fn drive_count(n: usize) -> String {
    let word = match (n % 100, n % 10) {
        (11..=14, _) => "дисков",
        (_, 1) => "диск",
        (_, 2..=4) => "диска",
        _ => "дисков",
    };
    format!("{n} {}", t(word, if n == 1 { "drive" } else { "drives" }))
}

/// The same arithmetic drives hit tests, keyboard navigation and painting.
pub(super) struct Cards {
    pub across: usize,
    pub count: usize,
    pub width: f32,
    pub top: f32,
    pub left: f32,
    pub stride: f32,
}

impl Cards {
    const GAP: f32 = 12.0;
    const HEADER: f32 = 52.0;

    pub fn card(&self, i: usize) -> Rect {
        let x = self.left + (i % self.across) as f32 * (self.width + Self::GAP);
        let y = self.top + Self::HEADER + (i / self.across) as f32 * self.stride;
        Rect::new(x, y, self.width, self.stride - Self::GAP)
    }

    pub fn height(&self) -> f32 {
        Self::HEADER + self.count.div_ceil(self.across) as f32 * self.stride + 6.0
    }

    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let col = ((x - self.left) / (self.width + Self::GAP)) as usize;
        let row = ((y - self.top - Self::HEADER) / self.stride) as usize;
        let i = row * self.across + col;
        (col < self.across && i < self.count && self.card(i).contains(x, y)).then_some(i)
    }
}

impl Finder {
    pub fn on_computer(&self) -> bool {
        self.folder().as_os_str() == COMPUTER
    }

    pub fn set_drives(&mut self, drives: Arc<[Drive]>) {
        if self.drives.as_deref() == Some(&drives) {
            return;
        }
        let locations_changed = self.drives().len() != drives.len() || self.drives().iter().zip(drives.iter()).any(|(a, b)| {
            a.path != b.path || a.label != b.label || a.kind != b.kind
        });
        self.drives = Some(drives);
        if locations_changed { self.rebuild_places(); }
        if self.on_computer() {
            if self.drive_index().is_none() {
                self.columns[0].lead = None;
            }
            self.menu_revision = self.menu_revision.wrapping_add(1);
            self.dirty.main = true;
        }
    }

    pub fn drives(&self) -> &[Drive] {
        self.drives.as_deref().unwrap_or_default()
    }

    pub(super) fn cards(&self) -> Cards {
        let body = self.body();
        let margin = if body.w < 360.0 { 12.0 } else { 20.0 };
        let width = (body.w - 2.0 * margin).max(1.0);
        let count = self.drives().len();
        let across = (((width + Cards::GAP) / (292.0 + Cards::GAP)) as usize).clamp(1, count.max(1));
        let width = (width + Cards::GAP) / across as f32 - Cards::GAP;
        let top = body.y - self.current().scroll.at();
        Cards { across, count, width, top, left: body.x + margin, stride: if width < 246.0 { 146.0 } else { 124.0 } }
    }

    fn drive_index(&self) -> Option<usize> {
        let path = self.current().lead.as_ref()?;
        self.drives().iter().position(|d| d.path == *path)
    }

    pub(super) fn unavailable_drive(&self, path: &Path) -> Option<usize> {
        if !root(path) { return None; }
        self.drives().iter().position(|d| d.path.as_os_str().eq_ignore_ascii_case(path.as_os_str()) && !d.space.accessible())
    }

    /// Keep a click on an empty drive or a disconnected share out of the
    /// directory reader too. Its status and a way to retry are on This PC.
    pub(super) fn open_place(&mut self, path: &Path) {
        if path.as_os_str() == TRASH {
            self.acts.push(Act::Trash);
        } else if let Some(i) = self.unavailable_drive(path) {
            self.go(Path::new(COMPUTER));
            self.select_drive(Some(i), true);
        } else {
            self.go(path);
        }
    }

    pub(super) fn selected_drive(&self) -> Option<&Drive> {
        if !self.on_computer() { return None; }
        self.drives().get(self.drive_index()?)
    }

    pub(super) fn ready_drive(&self) -> Option<&Path> {
        self.selected_drive().filter(|d| d.space.accessible()).map(Drive::path)
    }

    pub(super) fn select_drive(&mut self, index: Option<usize>, reveal: bool) {
        let path = index.and_then(|i| self.drives().get(i)).map(|d| d.path.clone());
        if self.current().lead != path {
            self.columns[0].lead = path;
            self.menu_revision = self.menu_revision.wrapping_add(1);
            self.dirty.main = true;
        }
        if reveal && let Some(i) = index {
            let cards = self.cards();
            let b = self.body();
            let card = cards.card(i);
            let above = card.y - b.y - 8.0;
            let below = card.bottom() - b.bottom() + 8.0;
            let dy = if above < 0.0 { above } else { below.max(0.0) };
            let to = self.current().scroll.at() + dy;
            self.columns[0].scroll.aim(to, (cards.height() - b.h).max(0.0));
        }
    }

    pub(super) fn drive_key(&mut self, key: Key, mods: Mods) -> bool {
        if mods.alt { return false; }
        let cards = self.cards();
        let (n, w) = (cards.count, cards.across);
        let page = w * ((self.body().h / cards.stride) as usize).max(1);
        let last = n.saturating_sub(1);
        let index = self.drive_index();
        let i = index.unwrap_or(0);
        let next = match key {
            Key::Enter => {
                self.run(Command::Open);
                return true;
            }
            Key::Escape if index.is_some() => {
                self.select_drive(None, false);
                return true;
            }
            Key::Home => 0,
            Key::End => last,
            Key::Tab if mods.shift => index.map_or(last, |i| i.checked_sub(1).unwrap_or(last)),
            Key::Tab => index.map_or(0, |i| if i == last { 0 } else { i + 1 }),
            Key::Up | Key::Left if index.is_none() => last,
            Key::Down | Key::Right if index.is_none() => 0,
            Key::Left => i.saturating_sub(1),
            Key::Right => i + 1,
            Key::Up => i.checked_sub(w).unwrap_or(i),
            Key::Down => if i / w < last / w { i + w } else { i },
            Key::PageUp => i.saturating_sub(page),
            Key::PageDown => i + page,
            _ => return false,
        };
        if n != 0 { self.select_drive(Some(next.min(last)), true); }
        true
    }

    pub(super) fn computer_status(&self) -> String {
        if let Some(d) = self.selected_drive() {
            return match d.space {
                Space::Ready { total, free } => {
                    let mut line = format!("{}:  {} {}", d.letter(), t("Занято", "Used"), capacity(total.saturating_sub(free)));
                    if self.body().w >= 410.0 {
                        line.push_str("  ·  ");
                        line.push_str(&d.space.caption());
                    } else if self.body().w >= 250.0 {
                        line.push_str("  ·  ");
                        line.push_str(&d.space.percentage());
                    }
                    line
                }
                _ => format!("{}:  {}", d.letter(), d.space.caption()),
            };
        }
        match &self.drives {
            Some(all) => {
                let ready = all.iter().filter(|d| d.space.accessible()).count();
                format!("{}  ·  {} {ready}", drive_count(all.len()), t("Доступно", "Available"))
            }
            None => t("Поиск дисков…", "Looking for drives…").into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::input::{Spot, Tool};

    fn shown() -> Finder {
        let mut f = Finder::new(Path::new(COMPUTER), Prefs::default());
        f.set_places(vec![Place::computer(), Place { label: "Корзина".into(), sign: Sign::Trash, path: TRASH.into(), location: true }]);
        f.set_drives(Arc::from([
            Drive::new('C', DriveKind::Local, "Windows", "NTFS", Space::measured(2 << 30, 8 << 30)),
            Drive::new('D', DriveKind::Removable, "", "", Space::Empty),
            Drive::new('Z', DriveKind::Network, "Сеть", "", Space::Slow),
        ]));
        f
    }

    fn mouse(r: Rect, clicks: u8) -> Mouse {
        Mouse { x: r.cx(), y: r.cy(), clicks, ..Default::default() }
    }

    #[test]
    fn computer_is_a_location_in_every_view_and_does_not_change_the_view() {
        for view in [View::Icons, View::List, View::Gallery, View::Columns] {
            let home = Path::new(r"C:\Users\А");
            let mut f = Finder::new(home, Prefs { view, ..Prefs::default() });
            f.set_places(vec![Place::computer()]);
            f.take_acts();
            let m = mouse(f.place_rect(0), 1);
            f.press(m);
            f.release(m);
            assert!(f.on_computer());
            assert_eq!(f.title(), computer_name());
            assert!(f.facts().back && !f.facts().up);
            assert!(f.take_acts().contains(&Act::Watch(Vec::new())));
            assert!(!f.can_arrange());
            assert_eq!(f.tools().into_iter().map(|t| t.0).collect::<Vec<_>>(), [Tool::Back, Tool::Forward, Tool::Refresh]);
            f.run(Command::Show(View::Gallery));
            f.back();
            assert_eq!((f.folder(), f.shape()), (home, view));
            f.forward();
            assert!(f.on_computer());
        }
    }

    #[test]
    fn computer_preserves_files_and_never_uses_its_shell_name_as_a_folder() {
        let mut f = shown();
        assert!(f.take_acts().iter().all(|a| matches!(a, Act::Order(_) | Act::Watch(_)) && !matches!(a, Act::Watch(p) if !p.is_empty())));
        f.select_drive(Some(0), false);
        assert!(f.chosen().is_empty() && f.facts().favorite.is_none());
        for command in [
            Command::Trash, Command::Cut, Command::Copy, Command::Rename, Command::Pack, Command::Unpack,
            Command::Paste, Command::NewFolder, Command::Twin, Command::MoveHere, Command::Alias,
            Command::Look, Command::Manual, Command::ViewOptions, Command::Find, Command::Gather,
        ] { f.run(command); }
        assert!(f.take_acts().is_empty());
        assert_eq!(f.drop_target(Spot::Place(0), 50.0), None);
        assert_eq!(f.drop_target(Spot::Tab(0), 300.0), None);
        assert_eq!(f.drop_target(Spot::Blank(0), 300.0), None);
        assert_eq!(f.drop_target(Spot::Drive(1), 300.0), None);
        assert_eq!(f.drop_target(Spot::Drive(0), 300.0), Some(Path::new("C:\\")));
        f.run(Command::CopyPath);
        f.run(Command::Info);
        assert_eq!(f.take_acts(), [Act::CopyText("C:\\".into()), Act::Info(vec!["C:\\".into()])]);
    }

    #[test]
    fn drive_card_opens_the_root_and_alt_up_works_without_a_selected_file() {
        let mut f = shown();
        let card = f.cards().card(0);
        f.press(mouse(card, 1));
        f.release(mouse(card, 1));
        assert_eq!(f.selected_drive().unwrap().letter(), 'C');
        assert!(f.status().contains("6 ГБ") && f.status().contains("2 ГБ") && f.status().contains("8 ГБ"));
        f.press(mouse(card, 2));
        f.release(mouse(card, 2));
        assert_eq!(f.folder(), Path::new("C:\\"));
        assert!(f.take_acts().contains(&Act::Watch(vec![PathBuf::from("C:\\")])));
        assert!(f.facts().up);
        f.key(Key::Up, Mods { alt: true, ..Default::default() });
        assert!(f.on_computer());
        assert_eq!(f.ready_drive(), Some(Path::new("C:\\")));
        f.key(Key::Enter, Mods::default());
        assert_eq!(f.folder(), Path::new("C:\\"));
        f.back();
        f.middle(mouse(card, 1));
        assert_eq!(f.tab_count(), 2);
        assert_eq!(f.tab_folder(1), Path::new("C:\\"));
        assert!(f.on_computer());
    }

    #[test]
    fn unavailable_sidebar_drives_do_not_open_in_the_directory_reader() {
        let mut f = shown();
        f.go(Path::new("C:\\"));
        f.take_acts();
        let m = mouse(f.place_rect(2), 1);
        f.press(m);
        f.release(m);
        assert!(f.on_computer());
        assert_eq!(f.selected_drive().unwrap().letter(), 'D');
        f.middle(m);
        assert_eq!(f.tab_count(), 1);
        f.run(Command::Go("Z:\\".into()));
        assert_eq!(f.selected_drive().unwrap().letter(), 'Z');
        assert!(f.take_acts().iter().all(|a| !matches!(a, Act::Watch(all) if !all.is_empty())));
        f.context(m);
        assert!(matches!(f.take_acts().as_slice(), [Act::Menu(items, ..)] if items.iter().all(|item| !matches!(item.command, Some(Command::WindowFor(_) | Command::Tab(_))))));
    }

    #[test]
    fn drive_selection_tracks_the_letter_not_the_position_after_an_eject() {
        let mut f = shown();
        f.letter('d');
        let previous = f.facts();
        assert_eq!(f.drive_index(), Some(1));
        assert!(f.matches_menu(&previous));
        f.take_acts();
        f.key(Key::Enter, Mods::default());
        assert_eq!(f.take_acts(), [Act::RefreshDrives]);
        assert!(f.on_computer() && f.ready_drive().is_none());
        let next = Drive::new('D', DriveKind::Removable, "Работа", "exFAT", Space::measured(1, 3));
        f.set_drives(Arc::from([next]));
        assert!(!f.matches_menu(&previous));
        assert_eq!(f.drive_index(), Some(0));
        assert_eq!(f.ready_drive(), Some(Path::new("D:\\")));
        assert_eq!(f.places.len(), 3);
        assert_eq!(f.places[1].sign, Sign::Stick);
        assert_eq!(f.places[2].sign, Sign::Trash);
        f.set_drives(Arc::from([]));
        assert!(f.ready_drive().is_none());
        f.key(Key::End, Mods::default());
        assert_eq!(f.places.len(), 2);
        assert_eq!(f.drive_index(), None);
    }

    #[test]
    fn a_wide_sidebar_shrinks_temporarily_to_keep_capacity_visible() {
        let mut f = shown();
        f.prefs.side = SIDE_MOST;
        f.select_drive(Some(0), false);
        f.set_size(LEAST.0, LEAST.1);
        assert!(f.cards().width >= 200.0);
        assert_eq!(f.status(), "C:  Занято 6 ГБ");
        assert_eq!(f.side_width(), LEAST.0 * 0.5);
        f.set_size(1120.0, 620.0);
        assert_eq!(f.side_width(), SIDE_MOST);
        assert!(f.status().contains("2 ГБ свободно из 8 ГБ"));
    }

    #[test]
    fn drive_grid_reflows_and_scrolls_with_keyboard_and_mouse() {
        let mut f = shown();
        f.set_drives(('A'..='Z').map(|l| Drive::new(l, DriveKind::Local, "", "", Space::Unknown)).collect());
        for (size, across) in [(LEAST, 1), ((920.0, 560.0), 2), ((1600.0, 720.0), 4)] {
            f.set_size(size.0, size.1);
            for _ in 0..80 { f.step(0.02); }
            assert_eq!(f.cards().across, across);
            f.key(Key::Home, Mods::default());
            f.key(Key::Down, Mods::default());
            assert_eq!(f.drive_index(), Some(across));
            f.key(Key::End, Mods::default());
            for _ in 0..80 { f.step(0.02); }
            let last = f.cards().card(25);
            assert!(last.y >= f.body().y && last.bottom() <= f.body().bottom() + 0.1);
            assert_eq!(f.spot(last.cx(), last.cy()), Spot::Drive(25));
            assert_eq!(f.cards().at(last.cx(), last.y - 5.0), None);
            f.wheel(last.cx(), last.cy(), 0.0, -300.0);
            for _ in 0..80 { f.step(0.02); }
            assert_eq!(f.current().scroll.at(), 0.0);
            let first = f.cards().card(0);
            assert_eq!(f.spot(first.cx(), first.cy()), Spot::Drive(0));
        }
    }

    #[test]
    fn trips_to_computer_work_from_the_menu_keyboard_and_address_bar() {
        let mut f = shown();
        let go = menus::go(&f.facts());
        assert!(go.iter().any(|r| r.command == Some(Command::Go(COMPUTER.into()))));
        f.go(Path::new("C:\\"));
        let chord = Mods { alt: true, ctrl: true, shift: false };
        assert!(f.key(Key::Char('c'), chord));
        assert!(f.on_computer());
        f.back();
        f.start_search();
        f.letter('t');
        assert!(f.key(Key::Char('c'), chord));
        assert!(f.on_computer() && !f.is_typing());
        f.run(Command::GoTo);
        assert!(f.key(Key::Char('c'), chord));
        assert!(f.on_computer() && !f.is_typing());
        for alias in ["Мой компьютер", "Этот компьютер", "THIS PC", "shell:MyComputerFolder", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"] {
            f.go(Path::new("C:\\"));
            f.run(Command::GoTo);
            f.paste_text(alias);
            f.key(Key::Enter, Mods::default());
            assert!(f.on_computer(), "{alias}");
        }
        f.take_acts();
        f.key(Key::F5, Mods::default());
        f.key(Key::Char('r'), Mods { ctrl: true, ..Default::default() });
        assert_eq!(f.take_acts(), [Act::RefreshDrives, Act::RefreshDrives]);
        let refresh = f.tools().into_iter().find(|t| t.0 == Tool::Refresh).unwrap().1;
        f.press(mouse(refresh, 1));
        f.release(mouse(refresh, 1));
        assert_eq!(f.take_acts(), [Act::RefreshDrives]);
    }

    #[test]
    fn computer_uses_binary_units_and_handles_no_total_and_impossible_free_room() {
        assert_eq!([0, 4096, 1 << 20, 1 << 30, 3 << 39, 1 << 60].map(capacity), ["0 Б", "4 КБ", "1 МБ", "1 ГБ", "1,5 ТБ", "1 ЭБ"]);
        assert_eq!(Space::measured(0, 0), Space::Unknown);
        assert_eq!(Space::measured(0, u64::MAX).used(), Some(1.0));
        assert_eq!(Space::measured(u64::MAX, 2).used(), Some(0.0));
        assert_eq!(Space::measured(10, 100).used(), Some(0.9));
        assert_eq!(Space::measured(0, 1000).percentage(), "100 %");
        assert_eq!(Space::measured(1, 1000).percentage(), "> 99 %");
        assert_eq!(Space::measured(101, 1000).percentage(), "< 90 %");
        assert_eq!(Space::measured(999, 1000).percentage(), "< 1 %");
        assert_eq!(Space::measured(1000, 1000).percentage(), "0 %");
        assert_eq!(Space::measured(2 << 30, 10 << 30).caption(), "2 ГБ свободно из 10 ГБ");
        for s in [Space::Reading, Space::Unknown, Space::Empty, Space::Denied, Space::Offline, Space::Slow] {
            assert!(s.used().is_none() && !s.caption().contains("0 Б"));
        }
        assert_eq!([1, 2, 5, 11, 21, 22, 26].map(drive_count), ["1 диск", "2 диска", "5 дисков", "11 дисков", "21 диск", "22 диска", "26 дисков"]);
    }
}
