//! The menus of the programs in the Dock, and what is asked for them while the pointer is still on its way.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_NULL};

use super::apps::{self, Window};
use super::recent::{self, Found, Login};
use super::worker::{self, APPS, TRASH};
use super::{Command, Desk, actions};
use crate::ui::menu::Item;
use crate::ui::stack::{Shelf, name_of};
use crate::ui::t;

/// A menu waits for its files no longer than this. On a Mac there is a pause before it too, of 50 to 170 ms.
const PATIENCE: Duration = Duration::from_millis(250);
/// More windows than this nobody looks for in a menu.
const WINDOWS: usize = 12;

/// What a row in the menu of a program does.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Opens a file with a program.
    Recent(String, PathBuf),
    Login(String, bool),
    /// The settings of Windows about what starts by itself.
    LoginPage,
    NewFinder,
}

pub struct Host {
    ask: Sender<recent::Ask>,
    told: Receiver<(String, Found)>,
    known: HashMap<String, Found>,
    /// The program under the pointer, whose files were asked for.
    near: Option<String>,
    /// The menu of this one was asked for, and opens once its files are known.
    waiting: Option<(String, Instant)>,
}

impl Host {
    pub fn new(window: isize) -> Host {
        let (send, told) = channel();
        let ask = recent::start(move |id, found| {
            let heard = send.send((id, found)).is_ok();
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) };
            heard
        });
        Host { ask, told, known: HashMap::new(), near: None, waiting: None }
    }

    /// Whether a menu is about to open.
    pub fn waits(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn forget(&mut self) {
        self.waiting = None;
    }
}

/// All that the menu of a program says.
#[derive(Clone, Copy)]
struct Program<'a> {
    id: &'a str,
    windows: &'a [Window],
    front: isize,
    pinned: bool,
    is_finder: bool,
    found: Option<&'a Found>,
}

/// The menu as on a Mac: its last files, its windows with a tick at the one in front, options, and what is done with all
/// of its windows.
fn menu(p: Program) -> Vec<Item<Command>> {
    let own = |c: fn(String) -> Command| c(p.id.to_string());
    let more = |d: Do| Command::Program(d);
    let mut items: Vec<Item<Command>> = Vec::new();
    let files = p.found.filter(|_| !p.is_finder).map_or(&[][..], |f| &f.files);
    items.extend(files.iter().map(|f| Item::new(name_of(f), more(Do::Recent(p.id.into(), f.clone()))).picture(None)));
    items.extend(p.windows.iter().take(WINDOWS).map(|w| Item::new(w.title.clone(), Command::Activate(w.hwnd)).checked(w.hwnd == p.front)));
    if !items.is_empty() {
        items.push(Item::separator());
    }
    if p.is_finder {
        items.extend([Item::new(t("Новое окно Finder", "New Finder Window"), more(Do::NewFinder)), Item::separator()]);
    } else {
        let mut options = vec![Item::new(t("Оставить в Dock", "Keep in Dock"), own(if p.pinned { Command::Unpin } else { Command::Pin })).checked(p.pinned)];
        if let Some(f) = p.found {
            let act = if f.login == Login::Elsewhere { Do::LoginPage } else { Do::Login(p.id.into(), f.login == Login::No) };
            options.push(Item::new(t("Открывать при входе", "Open at Login"), more(act)).checked(f.login != Login::No));
        }
        if !apps::is_packaged(p.id) {
            options.push(Item::new(t("Показать в Finder", "Show in Finder"), own(Command::ShowInFolder)));
        }
        items.extend([Item::dead(t("Параметры", "Options")).with(options), Item::separator()]);
    }
    if p.windows.is_empty() {
        items.push(Item::new(t("Открыть", "Open"), own(Command::Tile)));
    } else {
        items.push(Item::new(t("Показать все окна", "Show All Windows"), own(Command::Tile)));
        items.push(Item::new(t("Скрыть", "Hide"), own(Command::Hide)));
        items.push(Item::new(if p.is_finder { t("Закрыть окна", "Close Windows") } else { t("Завершить", "Quit") }, own(Command::Close)));
    }
    items
}

fn is_program(id: &str) -> bool {
    !Shelf::is_key(id) && !super::mini::is_key(id) && id != APPS && id != TRASH
}

impl Desk {
    /// The menu of a program.
    pub(super) fn program_menu(&self, id: &str) -> Vec<Item<Command>> {
        let windows = self.snapshot.apps.iter().find(|a| a.id == id).map_or(&[][..], |a| &a.windows);
        let pinned = self.pins.iter().any(|p| p.id == id);
        menu(Program { id, windows, front: self.snapshot.front_window, pinned, is_finder: id == worker::finder(), found: self.tiles.known.get(id) })
    }

    /// Asks about a program as soon as the pointer is on it.
    pub(super) fn meet_tile(&mut self, at: (f32, f32)) {
        if self.menu.is_some() || self.spread.is_some() || self.tiles.waits() || self.dock.carries() {
            return;
        }
        let near = self.dock.hit(at.0, at.1).map(|h| h.0.key.clone()).filter(|k| is_program(k) && *k != worker::finder());
        if near != self.tiles.near {
            if let Some(id) = &near {
                let _ = self.tiles.ask.send(recent::Ask::Look(id.clone()));
            }
            self.tiles.near = near;
        }
    }

    /// The right button was let go over an icon.
    pub(super) fn ask_tile_menu(&mut self, id: &str) {
        self.mark_icon(id);
        if is_program(id) && id != worker::finder() && !self.tiles.known.contains_key(id) {
            let _ = self.tiles.ask.send(recent::Ask::Look(id.into()));
            self.tiles.waiting = Some((id.into(), Instant::now()));
        } else {
            self.open_tile_menu(id);
        }
    }

    fn open_tile_menu(&mut self, id: &str) {
        let Some(r) = self.dock.icon(id) else { return };
        let items = self.tile_menu(id);
        self.open_dock_menu(items, r);
        // The pictures of the files come as those of a folder that shows a list.
        if self.menu.as_mut().is_some_and(|m| m.menus()[0].bare().next().is_some()) {
            self.shelf.list.begin();
        }
    }

    /// Takes in what was found, and opens the menu that waits for it. Returns whether one still does.
    pub(super) fn hear_of_programs(&mut self) -> bool {
        while let Ok((id, found)) = self.tiles.told.try_recv() {
            self.tiles.known.insert(id, found);
        }
        let due = |w: &(String, Instant), h: &HashMap<String, Found>| h.contains_key(&w.0) || w.1.elapsed() > PATIENCE;
        if let Some((id, _)) = self.tiles.waiting.take_if(|w| due(w, &self.tiles.known)) {
            self.open_tile_menu(&id);
        }
        self.tiles.waits()
    }

    pub(super) fn do_program(&mut self, what: Do) {
        match what {
            Do::Recent(id, file) => self.open_files(id, vec![file]),
            Do::Login(id, on) => {
                let pin = self.pins.iter().find(|p| p.id == id);
                let target = pin.map_or_else(String::new, |p| p.target.clone());
                let name = self.snapshot.looks.get(&id).map_or_else(|| apps::stem(&id), |l| l.name.clone());
                // Until it is done the menu says what was asked for.
                if let Some(f) = self.tiles.known.get_mut(&id) {
                    f.login = if on { Login::Yes } else { Login::No };
                }
                let _ = self.tiles.ask.send(recent::Ask::Login { id, name, target, on });
            }
            Do::LoginPage => actions::open(recent::PAGE),
            Do::NewFinder => match &self.finder {
                Some(f) => f.open(None),
                None => actions::open(worker::finder()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "c:\\просмотр.exe";

    fn window(hwnd: isize, title: &str) -> Window {
        Window { hwnd, title: title.into(), minimized: false }
    }

    fn names(all: &[Item<Command>]) -> Vec<&str> {
        all.iter().map(|i| if i.is_separator() { "—" } else { i.text.as_str() }).collect()
    }

    #[test]
    fn the_menu_of_a_program_is_in_the_order_of_a_mac() {
        let windows = [window(7, "Счёт.pdf"), window(9, "Фото.png")];
        let found = Found { files: ["C:\\a\\Отчёт.docx", "C:\\b\\Фото.png"].map(PathBuf::from).into(), login: Login::No };
        let p = Program { id: ID, windows: &windows, front: 9, pinned: true, is_finder: false, found: Some(&found) };
        let items = menu(p);
        assert_eq!(names(&items), ["Отчёт.docx", "Фото.png", "Счёт.pdf", "Фото.png", "—", "Параметры", "—", "Показать все окна", "Скрыть", "Завершить"]);
        assert_eq!(items.iter().map(|i| i.checked).collect::<Vec<_>>()[..4], [false, false, false, true]);
        assert!(items[0].picture.is_some() && items[2].picture.is_none());
        assert!(matches!(&items[1].command, Some(Command::Program(Do::Recent(id, f))) if id == ID && f.ends_with("Фото.png")));
        let options = &items[5].more;
        assert_eq!((names(options), options[0].checked, options[1].checked), (vec!["Оставить в Dock", "Открывать при входе", "Показать в Finder"], true, false));
        assert!(matches!(&options[0].command, Some(Command::Unpin(_))) && matches!(&options[1].command, Some(Command::Program(Do::Login(_, true)))));
        // Nothing is open, and nobody has answered yet.
        let items = menu(Program { windows: &[], pinned: false, found: None, ..p });
        assert_eq!(names(&items), ["Параметры", "—", "Открыть"]);
        assert_eq!(names(&items[0].more), ["Оставить в Dock", "Показать в Finder"]);
    }

    #[test]
    fn what_starts_by_other_means_leads_to_the_settings() {
        let found = Found { login: Login::Elsewhere, ..Found::default() };
        let items = menu(Program { id: "App_1!App", windows: &[], front: 0, pinned: false, is_finder: false, found: Some(&found) });
        assert_eq!(names(&items[0].more), ["Оставить в Dock", "Открывать при входе"], "a packaged program has no file to show");
        assert!(items[0].more[1].checked && matches!(items[0].more[1].command, Some(Command::Program(Do::LoginPage))));
    }

    #[test]
    fn the_finder_stays_where_it_is() {
        let windows = [window(3, "Документы")];
        let items = menu(Program { id: "explorer", windows: &windows, front: 1, pinned: false, is_finder: true, found: None });
        assert_eq!(names(&items), ["Документы", "—", "Новое окно Finder", "—", "Показать все окна", "Скрыть", "Закрыть окна"]);
    }
}
