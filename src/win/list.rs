//! A folder in the Dock that shows what is in it as a list: a menu of files with their pictures, in which every folder
//! has a branch of its own. The thread behind `shelf` reads them, each one when it is wanted.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;

use super::carry::{Carry, START_IN_LIST};
use super::{Command, Desk, held, shelf, stack, tile};
use crate::gfx::bitmap::Bitmap;
use crate::ui::menu::{Item, Menu, PICTURE};
use crate::ui::stack::{Shelf, Sort, Thing};
use crate::ui::t;

/// What is known while a list is open. All of it goes with the list.
#[derive(Default)]
pub struct List {
    /// The folder that was clicked, until it is read.
    waiting: Option<Shelf>,
    /// The order of everything in the list, which is open.
    sort: Option<Sort>,
    /// Folders that are being read for their branch, and files whose pictures are being made.
    reading: HashSet<PathBuf>,
    making: HashSet<PathBuf>,
    pictures: HashMap<PathBuf, Arc<Bitmap>>,
    /// Whether the button is down, and where that was on which file: it may be about to be dragged.
    down: bool,
    grab: Option<((f32, f32), PathBuf)>,
}

impl List {
    pub fn is_open(&self) -> bool {
        self.sort.is_some()
    }

    /// Another menu with files in it is open: they get their pictures as those of a list do.
    pub fn begin(&mut self) {
        self.sort = Some(Sort::Name);
    }

    /// Whether a list is about to open.
    pub fn waits(&self) -> bool {
        self.waiting.is_some()
    }

    /// What has to be read and made next for these menus. What was made already is put into them.
    fn wishes(&mut self, menus: &mut [Menu<Command>]) -> Vec<shelf::Ask> {
        let Some(sort) = self.sort else { return Vec::new() };
        let mut all = Vec::new();
        if let Some(p) = menus.iter().find_map(|m| m.lacks()).and_then(path_of)
            && self.reading.insert(p.clone())
        {
            all.push(shelf::Ask::Read(p.clone(), sort));
        }
        for m in menus.iter_mut() {
            if m.bare().filter_map(path_of).any(|p| self.pictures.contains_key(p)) {
                m.dress(|c| self.pictures.get(path_of(c)?).cloned());
            }
        }
        // The last sheet comes first, that is where the user looks. The ones that were asked for before are asked for
        // again: only the last list counts.
        let bare = || menus.iter().rev().flat_map(|m| m.bare()).filter_map(path_of);
        if bare().any(|p| !self.making.contains(p)) {
            self.making = bare().cloned().collect();
            all.push(shelf::Ask::Pictures(bare().cloned().collect()));
        }
        all
    }

    /// A folder was read: whoever has a branch for it can open that now.
    fn read(&mut self, path: &Path, inside: Option<&[Thing]>, menus: &mut [Menu<Command>]) {
        if self.reading.remove(path) {
            let rows = rows(inside);
            menus.iter_mut().for_each(|m| m.fill(|c| path_of(c).is_some_and(|p| p == path), &rows));
        }
    }

    /// A picture was made, of which only a copy is kept that is `side` pixels large: there may be hundreds of them.
    fn made(&mut self, path: &Path, picture: &Bitmap, side: f32, menus: &mut [Menu<Command>]) {
        if self.sort.is_some() {
            let l = picture.level(side);
            let small = Arc::new(Bitmap::new(l.w, l.h, l.px.clone()));
            menus.iter_mut().for_each(|m| m.dress(|c| path_of(c).filter(|p| *p == path).map(|_| small.clone())));
            self.pictures.insert(path.into(), small);
        }
    }
}

fn path_of(c: &Command) -> Option<&PathBuf> {
    match c {
        Command::Thing(p) | Command::Program(tile::Do::Recent(_, p)) => Some(p),
        _ => None,
    }
}

/// The rows for what is in a folder.
fn rows(inside: Option<&[Thing]>) -> Vec<Item<Command>> {
    let row = |x: &Thing| {
        let i = Item::new(x.name.clone(), Command::Thing(x.path.clone())).picture(None);
        if x.folder { i.later() } else { i }
    };
    match inside {
        None => vec![Item::dead(t("Нет доступа", "No Access"))],
        Some([]) => vec![Item::dead(t("Пусто", "Empty"))],
        Some(all) => all.iter().map(row).collect(),
    }
}

impl stack::Host {
    /// The menu has gone, or another one takes its place.
    pub fn end_list(&mut self) {
        if std::mem::take(&mut self.list).sort.is_some() {
            let _ = self.ask.send(shelf::Ask::Pictures(Vec::new()));
        }
    }
}

impl Desk {
    /// The icon of a folder was clicked that shows itself as a list. It opens as soon as the folder is read.
    pub(super) fn open_list(&mut self, shelf: &Shelf) {
        self.mark_icon(&shelf.key());
        if self.shelf.ask.send(shelf::Ask::Read(shelf.path.clone(), shelf.sort)).is_ok() {
            self.shelf.list.waiting = Some(shelf.clone());
        }
    }

    /// A folder was read: the one that was clicked, or one of a branch.
    pub(super) fn list_inside(&mut self, path: &Path, inside: Option<&[Thing]>) {
        if let Some(s) = self.shelf.list.waiting.take_if(|s| s.path == path) {
            let Some(r) = self.dock.icon(&s.key()) else { return };
            let items = rows(inside).into_iter().chain(stack::ending(&s, self.shelf.upright)).collect();
            self.open_dock_menu(items, r);
            self.shelf.list.sort = Some(s.sort);
        } else if let Some(m) = &mut self.menu {
            self.shelf.list.read(path, inside, m.menus());
        }
    }

    pub(super) fn list_picture(&mut self, path: &Path, picture: &Bitmap) {
        if let Some(m) = &mut self.menu {
            self.shelf.list.made(path, picture, PICTURE * self.k, m.menus());
        }
    }

    /// Lets a file be dragged out of the list that is open. Returns whether that has begun: then the list is gone.
    pub(super) fn drag_from_list(&mut self, at: (f32, f32), under: Option<&Command>) -> bool {
        if !self.shelf.list.is_open() {
            return false;
        }
        let now = held(VK_LBUTTON);
        let list = &mut self.shelf.list;
        let before = std::mem::replace(&mut list.down, now);
        if now && !before {
            list.grab = under.and_then(path_of).map(|p| (at, p.clone()));
        } else if !now {
            list.grab = None;
        }
        let Some((_, path)) = list.grab.take_if(|g| (at.0 - g.0.0).hypot(at.1 - g.0.1) > START_IN_LIST) else { return false };
        Carry::start(vec![path], self.dock_layer.id());
        self.let_menu_go(false);
        true
    }

    /// Asks for what the list that is open needs next.
    pub(super) fn run_list(&mut self) {
        if let Some(m) = &mut self.menu {
            for a in self.shelf.list.wishes(m.menus()) {
                let _ = self.shelf.ask.send(a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::gfx::text::Text;
    use crate::ui::menu::{Chain, DOCK_BRANCH};

    struct Yard(PathBuf);

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The menus of a list and the thread behind it, without any window.
    #[test]
    fn a_list_fills_as_the_pointer_goes_through_it() {
        let y = Yard(std::env::temp_dir().join(format!("orchard-test-{}-list", std::process::id())));
        std::fs::create_dir_all(y.0.join("А").join("Б").join("В")).unwrap();
        std::fs::write(y.0.join("А").join("письмо.txt"), "текст").unwrap();
        std::fs::write(y.0.join("заметка.txt"), "текст").unwrap();
        let (send, told) = channel();
        let ask = shelf::start(move |t| send.send(t).is_ok());
        let screen = (1440.0, 900.0);
        let mut text = Text::new();
        ask.send(shelf::Ask::Read(y.0.clone(), Sort::Name)).unwrap();
        let Ok(shelf::Told::Inside(_, first)) = told.recv_timeout(Duration::from_secs(20)) else { panic!("it is read") };
        let mut menu = Menu::new(rows(first.as_deref()), 600.0, 800.0, true, screen, &mut text);
        menu.wait = DOCK_BRANCH;
        let mut chain = Chain::new(menu, screen);
        let mut list = List { sort: Some(Sort::Name), ..List::default() };
        // The pointer rests on the first row of the last sheet: one folder after the other opens.
        let (start, mut asked) = (Instant::now(), Vec::new());
        while chain.menus.len() < 4 || chain.menus.iter().any(|m| m.bare().next().is_some()) {
            assert!(start.elapsed() < Duration::from_secs(20), "{} sheets, {asked:?}", chain.menus.len());
            let r = chain.menus.last().unwrap().rect;
            chain.point((r.cx(), r.y + 12.0), &mut text);
            chain.menus.iter_mut().for_each(|m| {
                m.step(1.0 / 60.0);
            });
            for a in list.wishes(&mut chain.menus) {
                if let shelf::Ask::Read(p, _) = &a {
                    asked.push(p.file_name().unwrap().to_string_lossy().into_owned());
                }
                ask.send(a).unwrap();
            }
            while let Ok(t) = told.recv_timeout(Duration::from_millis(5)) {
                match t {
                    shelf::Told::Inside(p, inside) => list.read(&p, inside.as_deref(), &mut chain.menus),
                    shelf::Told::Picture(p, b) => list.made(&p, &b, 32.0, &mut chain.menus),
                    shelf::Told::Look(..) | shelf::Told::Load(..) | shelf::Told::Landed(..) => {}
                }
            }
        }
        assert_eq!(asked, ["А", "Б", "В"], "each one once, and nothing before the pointer is there");
        let names = |i: usize| chain.menus[i].items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>();
        assert_eq!((names(0), names(1), names(2), names(3)), (vec!["А", "заметка.txt"], vec!["Б", "письмо.txt"], vec!["В"], vec!["Пусто"]));
        assert!(list.pictures.values().all(|b| b.full().w.max(b.full().h) <= 64), "only small copies stay");
    }

    #[test]
    fn a_folder_that_cannot_be_read_says_so() {
        assert!(matches!(rows(None).as_slice(), [i] if i.command.is_none() && i.text == "Нет доступа"));
    }
}
