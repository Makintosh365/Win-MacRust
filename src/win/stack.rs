//! Folders in the Dock on Windows: which there are, their menu, and what opens over them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use super::{Command, Desk, actions, config, list, shelf};
use crate::gfx::bitmap::Bitmap;
use crate::ui::dock::{Grip, Kind, Tile};
use crate::ui::menu::Item;
use crate::ui::stack::{Shelf, Sort, Thing, View};
use crate::ui::t;

/// What a row in the menu of a folder does.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open,
    Sort(Sort),
    View(View),
    Pile(bool),
    /// Shows it where it lies.
    Show,
    Remove,
}

pub struct Host {
    pub all: Vec<Shelf>,
    /// Names and icons, by path, and what is a folder.
    looks: HashMap<PathBuf, (String, Arc<Bitmap>, bool)>,
    pub ask: Sender<shelf::Ask>,
    /// What is in the folders that were looked into last, and pictures of it.
    pub inside: HashMap<PathBuf, Vec<Thing>>,
    pub pictures: HashMap<PathBuf, Arc<Bitmap>>,
    /// The icon the pointer is on, and the one that was clicked before its folder had been read.
    pub near: Option<String>,
    pub wanted: Option<String>,
    /// What is known about the list that is open.
    pub list: list::List,
    /// The Dock stands at a side: a Mac has no fan there.
    pub upright: bool,
}

impl Host {
    pub fn new(ask: Sender<shelf::Ask>) -> Host {
        let all = config::shelves().unwrap_or_else(shelf::first);
        let _ = ask.send(shelf::Ask::Keep(all.clone()));
        Host { all, looks: HashMap::new(), ask, inside: HashMap::new(), pictures: HashMap::new(), near: None, wanted: None, list: list::List::default(), upright: false }
    }

    pub fn find(&self, key: &str) -> Option<&Shelf> {
        self.all.iter().find(|s| s.key() == key)
    }

    pub fn name(&self, s: &Shelf) -> String {
        self.looks.get(&s.path).map_or_else(|| s.name(), |l| l.0.clone())
    }

    /// Whether it is a folder, as the thread that looks after them has found. The disk itself is not asked: one on a server
    /// that is gone would hold up all that is drawn.
    pub fn is_folder(&self, path: &Path) -> bool {
        self.looks.get(path).map_or_else(|| path.extension().is_none(), |l| l.2)
    }

    /// The icons between the line and the bin.
    pub fn tiles(&self) -> Vec<Tile> {
        let tile = |s: &Shelf| Tile { key: s.key(), name: self.name(s), kind: Kind::App, icon: self.looks.get(&s.path).map(|l| l.1.clone()), running: false, count: 0, grip: Grip::Shelf };
        self.all.iter().map(tile).collect()
    }

    /// The menu of a folder as on a Mac, or of a file.
    pub fn menu(&self, key: &str) -> Option<Vec<Item<Command>>> {
        let s = self.find(key)?;
        let mut items = if self.is_folder(&s.path) { looks(s, self.upright) } else { Vec::new() };
        items.extend([Item::dead(t("Параметры", "Options")).with(keeping(s).into()), Item::separator()]);
        items.push(row(s, &format!("{} «{}»", t("Открыть", "Open"), self.name(s)), Do::Open));
        Some(items)
    }
}

fn row(s: &Shelf, text: &str, what: Do) -> Item<Command> {
    Item::new(text, Command::Shelf(s.path.clone(), what))
}

/// How a folder is shown, with a line at the end.
fn looks(s: &Shelf, upright: bool) -> Vec<Item<Command>> {
    let mut items = vec![Item::dead(t("Сортировка", "Sort by"))];
    items.extend(Sort::ALL.map(|o| row(s, o.title(), Do::Sort(o)).checked(s.sort == o)));
    items.extend([Item::separator(), Item::dead(t("Показывать как", "Display as"))]);
    items.extend([row(s, t("Папка", "Folder"), Do::Pile(false)).checked(!s.pile), row(s, t("Стопка", "Stack"), Do::Pile(true)).checked(s.pile)]);
    items.extend([Item::separator(), Item::dead(t("Показывать содержимое как", "View content as"))]);
    items.extend(View::at(upright).map(|v| row(s, v.title(), Do::View(v)).checked(s.view.placed(upright) == v)));
    items.push(Item::separator());
    items
}

fn keeping(s: &Shelf) -> [Item<Command>; 2] {
    [row(s, t("Удалить из Dock", "Remove from Dock"), Do::Remove), row(s, t("Показать в Finder", "Show in Finder"), Do::Show)]
}

/// The last rows of the list of a folder: all that its menu has, and the way into the finder.
pub fn ending(s: &Shelf, upright: bool) -> [Item<Command>; 3] {
    let options = looks(s, upright).into_iter().chain(keeping(s)).collect();
    [Item::separator(), Item::dead(t("Параметры", "Options")).with(options), row(s, t("Открыть в Finder", "Open in Finder"), Do::Open)]
}

impl Desk {
    pub(super) fn shelf_news(&mut self, told: shelf::Told) {
        match told {
            shelf::Told::Look(path, name, icon, folder) => {
                self.shelf.looks.insert(path, (name, icon, folder));
                self.refresh_tiles();
                self.reread_spread();
            }
            shelf::Told::Load(path, load) => {
                self.dock.set_load(&Shelf::new(path).key(), load);
                self.dock_dirty = true;
            }
            shelf::Told::Landed(path) => {
                self.dock.hop_once(&Shelf::new(path).key());
                self.dock_dirty = true;
            }
            shelf::Told::Inside(path, inside) => {
                self.list_inside(&path, inside.as_deref());
                self.spread_inside(path, inside);
            }
            shelf::Told::Picture(path, picture) => {
                self.list_picture(&path, &picture);
                self.spread_picture(path, picture);
            }
        }
    }

    /// Writes down what has changed and shows it.
    pub(super) fn save_shelf(&mut self) {
        self.prefs.pen.shelves(&self.shelf.all);
        let _ = self.shelf.ask.send(shelf::Ask::Keep(self.shelf.all.clone()));
        self.refresh_tiles();
    }

    /// Takes over a new order.
    pub(super) fn arrange_shelf(&mut self, keys: &[String]) {
        self.shelf.all.sort_by_key(|s| keys.iter().position(|k| *k == s.key()).unwrap_or(usize::MAX));
        self.save_shelf();
    }

    pub(super) fn remove_shelf(&mut self, key: &str) {
        self.shelf.all.retain(|s| s.key() != key);
        self.save_shelf();
    }

    pub(super) fn change_shelf(&mut self, path: &Path, what: Do) {
        let Some(s) = self.shelf.all.iter_mut().find(|s| s.path == path) else { return };
        match what {
            Do::Open => return self.open_file(path),
            Do::Show => return self.show_file(path),
            Do::Remove => {
                let key = s.key();
                return self.remove_shelf(&key);
            }
            Do::Sort(o) => s.sort = o,
            Do::View(v) => s.view = v,
            Do::Pile(p) => s.pile = p,
        }
        self.save_shelf();
    }

    /// Opens a folder in the finder, and anything else with the program for it.
    pub(super) fn open_file(&self, path: &Path) {
        match &self.finder {
            Some(f) => f.open_any(path.into()),
            None => actions::open(path.to_string_lossy()),
        }
    }

    pub(super) fn show_file(&self, path: &Path) {
        match &self.finder {
            Some(f) => f.show(path.into()),
            None => actions::show_in_folder(&path.to_string_lossy()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_of_a_folder_has_its_options_in_a_branch() {
        // Any folder that is there: nothing is read or written.
        let s = Shelf { view: View::List, sort: Sort::Added, ..Shelf::new(std::env::temp_dir()) };
        let host = Host { all: vec![s.clone()], ..Host::new(std::sync::mpsc::channel().0) };
        let items = host.menu(&s.key()).unwrap();
        let names = |all: &[Item<Command>]| all.iter().map(|i| i.text.clone()).collect::<Vec<_>>();
        let marked: Vec<&str> = items.iter().filter(|i| i.checked).map(|i| i.text.as_str()).collect();
        assert_eq!(marked, ["Дата добавления", "Стопка", "Список"]);
        let options = &items[items.len() - 3];
        assert_eq!((options.text.as_str(), names(&options.more)), ("Параметры", vec!["Удалить из Dock".to_string(), "Показать в Finder".into()]));
        assert!(matches!(items.last().unwrap().command, Some(Command::Shelf(_, Do::Open))));
        // Under a list all of that is in the branch.
        let end = ending(&s, false);
        assert!(end[0].is_separator() && end[1].more.len() == items.len() - 3 + 2 && end[2].text == "Открыть в Finder");
        // At a side there is no fan, and a folder that had one shows a grid.
        let host = Host { all: vec![Shelf { view: View::Fan, ..s.clone() }], upright: true, ..host };
        let items = host.menu(&s.key()).unwrap();
        assert!(!names(&items).contains(&"Веер".to_string()) && items.iter().any(|i| i.checked && i.text == "Сетка"));
    }
}
