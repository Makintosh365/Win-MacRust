//! The menus of the finder and what their rows do. The menu bar belongs to another thread than the window: it gets the
//! `Facts` and builds the same menus from them.

use std::path::{Path, PathBuf};

use super::entry::items_text;
use super::input::Tool;
use super::*;
use crate::ui::menu::Item;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    NewWindow,
    /// A window for a folder that is not on view.
    WindowFor(PathBuf),
    NewFolder,
    /// A new folder with what is chosen in it.
    Gather,
    Open,
    /// In the program with this id.
    OpenIn(String),
    OpenWith,
    Explore,
    Original,
    Keep,
    Favorite(PathBuf, bool),
    Tag(Option<Tag>),
    Close,
    Tab(TabDo),
    Minimize,
    Zoom,
    FullScreen,
    Put(Tile),
    PutBack,
    Info,
    Rename,
    Twin,
    Alias,
    Pack,
    Unpack,
    Look,
    Trash,
    Find,
    Undo,
    Redo,
    Cut,
    Copy,
    CopyPath,
    Paste,
    MoveHere,
    All,
    Deselect,
    Show(View),
    ViewOptions,
    Manual,
    CleanUp,
    Sort(Sort),
    FoldersFirst,
    Hidden,
    Side,
    Preview,
    PathBar,
    StatusBar,
    TabBar,
    Toolbar,
    Back,
    Forward,
    Up,
    Go(PathBuf),
    /// To a path that is typed.
    GoTo,
    RefreshDrives,
}

/// What the menus have to know about the window.
#[derive(Clone)]
pub struct Facts {
    revision: u64,
    pub prefs: Prefs,
    pub dock: bool,
    pub shortcut: bool,
    pub favorite: Option<(PathBuf, bool)>,
    pub computer: bool,
    /// The selected drive and whether it is available for opening.
    pub drive: Option<(PathBuf, bool)>,
    /// Colours shared by all selected files, and whether any file has a colour.
    pub tags: (u8, bool),
    /// Whether icons can be positioned here, and whether that is the current layout.
    pub manual: Option<bool>,
    /// How many are chosen, the name if it is one, and whether that is a folder.
    pub chosen: usize,
    pub name: Option<String>,
    pub folder: bool,
    pub archive: bool,
    pub count: usize,
    pub back: bool,
    pub forward: bool,
    pub up: bool,
    pub undo: Option<String>,
    pub redo: Option<String>,
    pub clip: usize,
    /// Which tab is on view, and how many there are.
    pub tab: usize,
    pub tabs: usize,
    /// The programs for the files that are chosen, if they are all of one kind and it is known.
    pub programs: Vec<Program>,
    /// Folders that were on view before, with their names.
    pub recent: Vec<(String, PathBuf)>,
    pub places: Vec<Place>,
    /// The window fills the display, or stands where it was put.
    pub full: bool,
    pub placed: bool,
}

pub type Row = Item<Command>;

fn row(ru: &'static str, en: &'static str, sign: Sign, c: Command) -> Row {
    Item::new(t(ru, en), c).sign(sign)
}

/// Greyed out unless it can be done now.
fn when(can: bool, item: Row) -> Row {
    if can { item } else { Row { command: None, ..item } }
}

/// "«Отчёт»" or "3 объекта", for the end of a row.
fn what(f: &Facts) -> String {
    match &f.name {
        Some(n) if n.chars().count() > 28 => format!(" «{}…»", n.chars().take(27).collect::<String>().trim_end()),
        Some(n) => format!(" «{n}»"),
        None if f.chosen > 1 => format!(" ({})", items_text(f.chosen)),
        None => String::new(),
    }
}

/// The programs in a branch, the usual one by itself at the top, or only the question of Windows as long as they are not
/// known (scenes 134 to 137).
fn open_with(f: &Facts) -> Row {
    let other = Item::new(t("Открыть в программе…", "Open With…"), Command::OpenWith);
    let Some((first, rest)) = f.programs.split_first() else { return when(f.chosen == 1 && !f.folder, other) };
    let row = |p: &Program, name: String| Item::new(name, Command::OpenIn(p.id.clone())).picture(p.icon.clone());
    let mut all = vec![row(first, format!("{} {}", first.name, t("(по умолчанию)", "(default)"))), Item::separator()];
    if !rest.is_empty() {
        all.extend(rest.iter().map(|p| row(p, p.name.clone())));
        all.push(Item::separator());
    }
    if f.chosen == 1 {
        all.push(Item { text: t("Другая…", "Other…").into(), ..other });
    }
    Item::dead(t("Открыть в программе", "Open With")).with(all)
}

/// An archive is taken apart, everything else put into one.
fn packing(f: &Facts) -> Row {
    let (word, c) = if f.archive { (t("Распаковать", "Expand"), Command::Unpack) } else { (t("Сжать", "Compress"), Command::Pack) };
    Item::new(format!("{word}{}", what(f)), c).sign(Sign::Archive)
}

fn favorite(path: &Path, pinned: bool) -> Row {
    let (ru, en) = if pinned { ("Убрать из бокового меню", "Remove from Sidebar") } else { ("Добавить в боковое меню", "Add to Sidebar") };
    row(ru, en, Sign::Side, Command::Favorite(path.into(), !pinned))
}

fn tags(f: &Facts) -> Row {
    let title = t("Метки", "Tags");
    if f.chosen == 0 {
        return Item::dead(title);
    }
    let mut rows: Vec<_> = Tag::ALL.into_iter().map(|tag| {
        Item::new(tag.title(), Command::Tag(Some(tag))).picture(Some(tag.dot())).checked(f.tags.0 & tag.bit() != 0)
    }).collect();
    rows.push(Item::separator());
    rows.push(when(f.tags.1, Item::new(t("Снять все метки", "Remove All Tags"), Command::Tag(None))));
    Item::dead(title).with(rows)
}

pub fn file(f: &Facts) -> Vec<Row> {
    if f.computer {
        let mut all = vec![
            row("Новое окно Finder", "New Finder Window", Sign::NewWindow, Command::NewWindow).hint("Ctrl+N"),
            row("Новая вкладка", "New Tab", Sign::Twins, Command::Tab(TabDo::New)).hint("Ctrl+T"),
            Item::separator(),
        ];
        all.extend(of_drives(f));
        all.push(Item::separator());
        if f.tabs > 1 {
            all.push(row("Закрыть вкладку", "Close Tab", Sign::Close, Command::Tab(TabDo::Close(f.tab))).hint("Ctrl+W"));
        }
        all.push(row("Закрыть окно", "Close Window", Sign::Close, Command::Close).hint(if f.tabs > 1 { "Ctrl+Shift+W" } else { "Ctrl+W" }));
        return all;
    }
    let (any, one) = (f.chosen > 0, f.chosen == 1);
    let mut all = vec![
        row("Новое окно Finder", "New Finder Window", Sign::NewWindow, Command::NewWindow).hint("Ctrl+N"),
        row("Новая папка", "New Folder", Sign::NewFolder, Command::NewFolder).hint("Ctrl+Shift+N"),
        when(any, Item::new(format!("{}{}", t("Новая папка из", "New Folder with"), if any { what(f) } else { t(" выделенного", " Selection").into() }), Command::Gather)),
        row("Новая вкладка", "New Tab", Sign::Twins, Command::Tab(TabDo::New)).hint("Ctrl+T"),
        when(any, row("Открыть", "Open", Sign::Open, Command::Open).hint("Ctrl+O")),
        open_with(f),
        row("Закрыть окно", "Close Window", Sign::Close, Command::Close).hint(if f.tabs > 1 { "Ctrl+Shift+W" } else { "Ctrl+W" }),
        Item::separator(),
        row("Свойства", "Get Info", Sign::Info, Command::Info).hint("Ctrl+I"),
        when(one, row("Переименовать", "Rename", Sign::Pencil, Command::Rename).hint("Enter")),
        when(any, packing(f)),
        when(any, row("Дублировать", "Duplicate", Sign::Twins, Command::Twin).hint("Ctrl+D")),
        when(any, row("Создать ярлык", "Make Alias", Sign::Alias, Command::Alias)),
        when(any, row("Быстрый просмотр", "Quick Look", Sign::Eye, Command::Look).hint("Ctrl+Y")),
        Item::separator(),
        row("Показать в Проводнике", "Show in Explorer", Sign::Folder, Command::Explore),
        Item::separator(),
        when(any, row("Переместить в Корзину", "Move to Trash", Sign::Trash, Command::Trash).hint("Ctrl+Backspace")),
        Item::separator(),
        tags(f),
        row("Найти", "Find", Sign::Search, Command::Find).hint("Ctrl+F"),
    ];
    let at = all.iter().position(|i| i.command == Some(Command::Explore)).unwrap();
    if f.dock {
        all.insert(at, when(one, row("Добавить в Dock", "Add to Dock", Sign::Plus, Command::Keep)));
    }
    if let Some((path, pinned)) = &f.favorite {
        all.insert(at, favorite(path, *pinned));
    }
    if f.shortcut {
        all.insert(at, row("Показать оригинал", "Show Original", Sign::Link, Command::Original));
    }
    if f.tabs > 1 {
        let at = all.iter().position(|i| i.command == Some(Command::Close)).unwrap_or(0);
        all.insert(at, row("Закрыть вкладку", "Close Tab", Sign::Close, Command::Tab(TabDo::Close(f.tab))).hint("Ctrl+W"));
    }
    all
}

/// The menu over a tab. The first four rows are those of the recording (`docs/micro/tabmenu`).
pub fn of_tab(f: &Facts, i: usize) -> Vec<Row> {
    let tab = |ru: &'static str, en: &'static str, what: TabDo| Item::new(t(ru, en), Command::Tab(what));
    vec![
        tab("Закрыть вкладку", "Close Tab", TabDo::Close(i)).sign(Sign::Close),
        when(f.tabs > 1, tab("Закрыть другие вкладки", "Close Other Tabs", TabDo::CloseOthers(i)).sign(Sign::Close)),
        when(i + 1 < f.tabs, tab("Закрыть вкладки справа", "Close Tabs to the Right", TabDo::CloseRight(i)).sign(Sign::Close)),
        when(f.tabs > 1, tab("Переместить вкладку в новое окно", "Move Tab to New Window", TabDo::Leave(i)).sign(Sign::NewWindow)),
        Item::separator(),
        tab("Новая вкладка", "New Tab", TabDo::New).sign(Sign::Twins),
    ]
}

/// The menu over a place in the sidebar.
pub fn of_place(path: &Path, pinned: bool) -> Vec<Row> {
    let mut items = vec![
        row("Открыть в новой вкладке", "Open in New Tab", Sign::Twins, Command::Tab(TabDo::Open(path.into()))),
        row("Открыть в новом окне", "Open in New Window", Sign::NewWindow, Command::WindowFor(path.into())),
    ];
    if pinned {
        items.extend([Item::separator(), favorite(path, true)]);
    }
    items
}

fn refresh_drives() -> Row {
    row("Обновить", "Refresh", Sign::Refresh, Command::RefreshDrives).hint("F5")
}

pub(super) fn of_drives(f: &Facts) -> Vec<Row> {
    let mut items = Vec::new();
    if let Some((path, available)) = &f.drive {
        items.push(when(*available, row("Открыть", "Open", Sign::Open, Command::Open).hint("Enter")));
        if *available {
            items.extend(of_place(path, false));
            items.push(row("Свойства", "Properties", Sign::Info, Command::Info).hint("Ctrl+I"));
        }
        items.push(row("Скопировать путь", "Copy as Pathname", Sign::Link, Command::CopyPath).hint("Ctrl+Shift+C"));
        items.push(Item::separator());
    }
    items.push(refresh_drives());
    items
}

pub fn edit(f: &Facts) -> Vec<Row> {
    if f.computer {
        return vec![
            when(f.drive.is_some(), row("Скопировать путь", "Copy as Pathname", Sign::Link, Command::CopyPath).hint("Ctrl+Shift+C")),
            when(f.drive.is_some(), Item::new(t("Снять выделение", "Deselect All"), Command::Deselect).hint("Ctrl+Shift+A")),
        ];
    }
    let any = f.chosen > 0;
    let named = |ru: &'static str, en: &'static str, of: &Option<String>| match of {
        Some(o) => format!("{} {o}", t(ru, en)),
        None => t(ru, en).to_string(),
    };
    let files = |ru: &'static str, en: &'static str| if any { format!("{}{}", t(ru, en), what(f)) } else { t(ru, en).to_string() };
    let paste = if f.clip > 1 { format!("{} ({})", t("Вставить", "Paste"), items_text(f.clip)) } else { t("Вставить", "Paste").into() };
    vec![
        when(f.undo.is_some(), Item::new(named("Отменить", "Undo", &f.undo), Command::Undo).sign(Sign::Undo).hint("Ctrl+Z")),
        when(f.redo.is_some(), Item::new(named("Повторить", "Redo", &f.redo), Command::Redo).sign(Sign::Redo).hint("Ctrl+Shift+Z")),
        Item::separator(),
        when(any, row("Вырезать", "Cut", Sign::Scissors, Command::Cut).hint("Ctrl+X")),
        when(any, Item::new(files("Скопировать", "Copy"), Command::Copy).sign(Sign::Copy).hint("Ctrl+C")),
        when(f.clip > 0, Item::new(paste, Command::Paste).sign(Sign::Paste).hint("Ctrl+V")),
        when(f.clip > 0, Item::new(t("Переместить сюда", "Move Item Here"), Command::MoveHere).hint("Ctrl+Alt+V")),
        when(f.count > 0, row("Выбрать все", "Select All", Sign::All, Command::All).hint("Ctrl+A")),
        when(any, Item::new(t("Снять выделение", "Deselect All"), Command::Deselect).hint("Ctrl+Shift+A")),
        Item::separator(),
        row("Скопировать путь", "Copy as Pathname", Sign::Link, Command::CopyPath).hint("Ctrl+Shift+C"),
    ]
}

fn views(f: &Facts) -> Vec<Row> {
    let all = [(View::Icons, "Значки", "as Icons", Sign::Grid, "Ctrl+1"), (View::List, "Список", "as List", Sign::List, "Ctrl+2"), (View::Columns, "Колонки", "as Columns", Sign::Columns, "Ctrl+3"), (View::Gallery, "Галерея", "as Gallery", Sign::Gallery, "Ctrl+4")];
    all.map(|(v, ru, en, sign, hint)| row(ru, en, sign, Command::Show(v)).hint(hint).checked(f.prefs.view == v)).into()
}

fn orders(f: &Facts) -> Vec<Row> {
    let mut all = Vec::new();
    if let Some(manual) = f.manual {
        all.push(Item::new(t("Вручную", "None"), Command::Manual).checked(manual));
        if manual {
            all.push(Item::new(t("Собрать по сетке", "Clean Up"), Command::CleanUp));
        }
        all.push(Item::separator());
    }
    all.extend(Sort::ALL.iter().map(|s| Item::new(s.title(), Command::Sort(*s)).checked(f.manual != Some(true) && f.prefs.order.by == *s)));
    all.push(Item::separator());
    all.push(Item::new(t("Папки сверху", "Folders on Top"), Command::FoldersFirst).checked(f.prefs.order.folders_first));
    all
}

/// The orders as rows of their own under "Сортировка".
fn sorting(f: &Facts) -> Row {
    Item::dead(t("Сортировка", "Sort By")).with(orders(f)).sign(Sign::Groups)
}

fn view_options() -> Row {
    row("Параметры вида", "View Options", Sign::Dial, Command::ViewOptions).hint("Ctrl+J")
}

pub fn view(f: &Facts) -> Vec<Row> {
    let p = &f.prefs;
    let turn = |on: bool, hide: (&'static str, &'static str), show: (&'static str, &'static str), c: Command| {
        let (ru, en) = if on { hide } else { show };
        Item::new(t(ru, en), c)
    };
    let mut all = if f.computer {
        vec![refresh_drives()]
    } else {
        let mut views = views(f);
        views.extend([Item::separator(), sorting(f), view_options()]);
        views
    };
    all.extend([
        Item::separator(),
        when(f.tabs == 1, turn(p.tab_bar || f.tabs > 1, ("Скрыть панель вкладок", "Hide Tab Bar"), ("Показать панель вкладок", "Show Tab Bar"), Command::TabBar).hint("Ctrl+Shift+T")),
        turn(p.side_open, ("Скрыть боковое меню", "Hide Sidebar"), ("Показать боковое меню", "Show Sidebar"), Command::Side).sign(Sign::Side).hint("Ctrl+Alt+S"),
        turn(p.preview, ("Скрыть просмотр", "Hide Preview"), ("Показать просмотр", "Show Preview"), Command::Preview),
        turn(p.path_bar, ("Скрыть строку пути", "Hide Path Bar"), ("Показать строку пути", "Show Path Bar"), Command::PathBar),
        turn(p.status_bar, ("Скрыть строку состояния", "Hide Status Bar"), ("Показать строку состояния", "Show Status Bar"), Command::StatusBar),
        turn(p.toolbar, ("Скрыть панель инструментов", "Hide Toolbar"), ("Показать панель инструментов", "Show Toolbar"), Command::Toolbar).hint("Ctrl+Alt+T"),
        Item::separator(),
        turn(p.order.hidden, ("Не показывать скрытые файлы", "Hide Hidden Files"), ("Показать скрытые файлы", "Show Hidden Files"), Command::Hidden).sign(Sign::Hidden).hint("Ctrl+Shift+."),
        Item::separator(),
        turn(f.full, ("Выйти из полноэкранного режима", "Exit Full Screen"), ("Во весь экран", "Enter Full Screen"), Command::FullScreen).hint("F11"),
    ]);
    if f.computer {
        all.retain(|i| !matches!(i.command, Some(Command::Preview | Command::Hidden)));
        if let Some(i) = all.windows(2).position(|a| a.iter().all(Item::is_separator)) { all.remove(i); }
    }
    all
}

/// Where the window can go: for the menu "Окно" of the bar ("window9").
pub fn placing(f: &Facts) -> Vec<Row> {
    let to = |ru: &'static str, en: &'static str, tile: Tile| when(!f.full, Item::new(t(ru, en), Command::Put(tile)));
    vec![
        when(!f.full, Item::new(t("Заполнить", "Fill"), Command::Put(Tile::Fill))),
        Item::separator(),
        to("Левая половина", "Left Half", Tile::Left),
        to("Правая половина", "Right Half", Tile::Right),
        to("Верхняя половина", "Top Half", Tile::Top),
        to("Нижняя половина", "Bottom Half", Tile::Bottom),
        Item::separator(),
        to("Вверху слева", "Top Left", Tile::TopLeft),
        to("Вверху справа", "Top Right", Tile::TopRight),
        to("Внизу слева", "Bottom Left", Tile::BottomLeft),
        to("Внизу справа", "Bottom Right", Tile::BottomRight),
        Item::separator(),
        when(f.placed && !f.full, Item::new(t("Вернуть прежний размер", "Return to Previous Size"), Command::PutBack)),
        Item::separator(),
        when(f.tabs > 1, Item::new(t("Показать предыдущую вкладку", "Show Previous Tab"), Command::Tab(TabDo::Previous)).hint("Ctrl+Shift+Tab")),
        when(f.tabs > 1, Item::new(t("Показать следующую вкладку", "Show Next Tab"), Command::Tab(TabDo::Next)).hint("Ctrl+Tab")),
        when(f.tabs > 1, Item::new(t("Переместить вкладку в новое окно", "Move Tab to New Window"), Command::Tab(TabDo::Leave(f.tab)))),
    ]
}


pub fn go(f: &Facts) -> Vec<Row> {
    let mut all = vec![
        when(f.back, row("Назад", "Back", Sign::Back, Command::Back).hint("Ctrl+[")),
        when(f.forward, row("Вперёд", "Forward", Sign::Forward, Command::Forward).hint("Ctrl+]")),
        when(f.up, row("Вмещающая папка", "Enclosing Folder", Sign::Up, Command::Up).hint("Ctrl+↑")),
        Item::separator(),
    ];
    let place = |p: &Place| {
        let item = Item::new(p.label.clone(), Command::Go(p.path.clone())).sign(p.sign);
        if p.path.as_os_str() == COMPUTER { item.hint("Ctrl+Alt+C") } else { item }
    };
    all.extend(f.places.iter().filter(|p| !p.location).map(place));
    all.push(Item::separator());
    all.extend(f.places.iter().filter(|p| p.location).map(place));
    all.push(Item::separator());
    let recent: Vec<Row> = f.recent.iter().map(|(name, p)| Item::new(name.clone(), Command::Go(p.clone())).sign(Sign::Folder)).collect();
    all.push(Item::dead(t("Недавние папки", "Recent Folders")).with(recent));
    all.push(Item::new(t("Переход к папке…", "Go to Folder…"), Command::GoTo).hint("Ctrl+Shift+G"));
    all
}

/// The menu over a file or a folder (scene 75).
pub fn of_file(f: &Facts) -> Vec<Row> {
    let one = f.chosen == 1;
    let mut all = vec![row("Открыть", "Open", Sign::Open, Command::Open)];
    if one && f.folder {
        all.push(row("Открыть в новой вкладке", "Open in New Tab", Sign::Twins, Command::Tab(TabDo::Chosen)));
    } else if one || !f.programs.is_empty() {
        all.push(open_with(f));
    }
    all.extend([
        Item::separator(),
        row("Переместить в Корзину", "Move to Trash", Sign::Trash, Command::Trash),
        Item::separator(),
        row("Свойства", "Get Info", Sign::Info, Command::Info),
        when(one, row("Переименовать", "Rename", Sign::Pencil, Command::Rename)),
        packing(f),
        row("Дублировать", "Duplicate", Sign::Twins, Command::Twin),
        row("Создать ярлык", "Make Alias", Sign::Alias, Command::Alias),
        row("Быстрый просмотр", "Quick Look", Sign::Eye, Command::Look),
        Item::separator(),
        Item::new(t("Скопировать", "Copy"), Command::Copy).sign(Sign::Copy),
        row("Вырезать", "Cut", Sign::Scissors, Command::Cut),
        row("Скопировать путь", "Copy as Pathname", Sign::Link, Command::CopyPath),
        Item::separator(),
    ]);
    if f.chosen > 1 {
        all.push(Item::new(format!("{}{}", t("Новая папка из", "New Folder with"), what(f)), Command::Gather).sign(Sign::NewFolder));
    }
    if f.shortcut {
        all.push(row("Показать оригинал", "Show Original", Sign::Link, Command::Original));
    }
    if let Some((path, pinned)) = &f.favorite {
        all.push(favorite(path, *pinned));
    }
    if one && f.dock {
        all.push(row("Добавить в Dock", "Add to Dock", Sign::Plus, Command::Keep));
    }
    all.push(row("Показать в Проводнике", "Show in Explorer", Sign::Folder, Command::Explore));
    all.extend([Item::separator(), tags(f)]);
    all
}

/// The menu over free room (scene 79).
pub fn of_folder(f: &Facts) -> Vec<Row> {
    let mut all = vec![row("Новая папка", "New Folder", Sign::NewFolder, Command::NewFolder), Item::separator(), row("Свойства", "Get Info", Sign::Info, Command::Info), Item::separator()];
    if f.clip > 0 {
        all.extend([row("Вставить", "Paste", Sign::Paste, Command::Paste), Item::separator()]);
    }
    if let Some((path, pinned)) = &f.favorite {
        all.extend([favorite(path, *pinned), Item::separator()]);
    }
    all.extend([Item::dead(t("Вид", "View")).with(views(f)).sign(Sign::Grid), sorting(f), view_options(), Item::separator(), row("Показать в Проводнике", "Show in Explorer", Sign::Folder, Command::Explore)]);
    all
}

pub fn of_headings(f: &Facts) -> Vec<Row> {
    orders(f)
}

impl Finder {
    /// The ending all chosen files have in common.
    pub(super) fn common_ending(&self) -> Option<String> {
        let (first, rest) = self.chosen().split_first()?;
        let ending = first.path.extension().filter(|_| !first.folder)?.to_string_lossy().to_lowercase();
        let same = |e: &Entry| !e.folder && e.path.extension().is_some_and(|x| {
            let other = x.to_string_lossy();
            other.eq_ignore_ascii_case(&ending) || !other.is_ascii() && other.to_lowercase() == ending
        });
        rest.iter().all(|e| same(e)).then_some(ending)
    }

    /// A new request supersedes the pending one for this window. Returning to a superseded
    /// extension must ask for it again, even if the previous reader never reached it.
    pub(super) fn ask_programs(&mut self) -> bool {
        let Some(e) = &self.ending else { return false };
        if self.programs.contains_key(e) {
            return false;
        }
        if self.want_programs.as_ref() != Some(e) {
            self.want_programs = Some(e.clone());
            self.acts.push(Act::Programs(e.clone()));
        }
        true
    }

    pub fn set_programs(&mut self, ending: String, all: Vec<Program>) {
        if self.want_programs.as_ref() == Some(&ending) {
            self.want_programs = None;
        }
        // Each entry owns the icons of up to twelve applications.
        if self.programs.len() >= 24 {
            self.programs.retain(|ext, _| Some(ext) == self.ending.as_ref());
        }
        self.programs.insert(ending, all);
        self.menu_revision = self.menu_revision.wrapping_add(1);
    }

    /// Opens the menu that waits for the programs, with or without them.
    pub(super) fn step_late(&mut self, dt: f32) -> bool {
        /// Longer than this nobody waits for a menu.
        const MOST: f32 = 0.2;
        let Some((x, y, since)) = self.late else { return false };
        if self.ask_programs() && since < MOST {
            self.late = Some((x, y, since + dt));
        } else {
            self.late = None;
            self.acts.push(Act::Menu(of_file(&self.facts()), x, y));
        }
        true
    }

    /// The menu bar lives on another thread. Rebuild the shared menu only after a change.
    pub fn matches_menu(&self, f: &Facts) -> bool {
        f.revision == self.menu_revision && f.prefs == self.prefs && f.dock == self.dock
            && f.tab == self.tabs.at && f.tabs == self.tab_count() && f.full == self.full && f.placed == self.placed
            && f.undo == self.undo && f.redo == self.redo && f.clip == self.clip
            && f.back != self.past.is_empty() && f.forward != self.future.is_empty()
    }

    pub fn facts(&self) -> Facts {
        let chosen = self.chosen();
        let one = chosen.first().filter(|_| chosen.len() == 1);
        Facts {
            revision: self.menu_revision,
            prefs: self.prefs.clone(),
            dock: self.dock,
            shortcut: one.is_some() && self.ending.as_deref() == Some("lnk"),
            favorite: self.favorite_target(),
            computer: self.on_computer(),
            drive: self.selected_drive().map(|d| (d.path().into(), d.space.accessible())),
            tags: self.tags.selection(chosen),
            manual: self.can_arrange().then_some(self.free_grid.is_some()),
            chosen: chosen.len(),
            name: one.map(|e| e.label.clone()),
            folder: one.is_some_and(|e| e.folder),
            archive: one.is_some_and(|e| !e.folder && e.path.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip"))),
            count: self.count(),
            back: !self.past.is_empty(),
            forward: !self.future.is_empty(),
            up: !self.on_computer() && (self.folder().parent().is_some() || computer::root(self.folder())),
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            clip: self.clip,
            tab: self.tabs.at,
            tabs: self.tab_count(),
            programs: self.ending.as_ref().and_then(|e| self.programs.get(e).cloned()).unwrap_or_default(),
            recent: self.recent.iter().filter(|p| *p != self.folder()).take(10).map(|p| (self.name_of(p), p.clone())).collect(),
            places: self.places.clone(),
            full: self.full,
            placed: self.placed,
        }
    }

    pub(super) fn opens_menu(&self, tool: Tool) -> bool {
        matches!(tool, Tool::Views | Tool::Sort | Tool::More | Tool::Rest)
    }

    pub(super) fn tool_menu(&mut self, tool: Tool) {
        let f = self.facts();
        let items = match tool {
            Tool::Views => views(&f),
            Tool::Sort => orders(&f),
            Tool::Rest => {
                let mut all = vec![row("Новая папка", "New Folder", Sign::NewFolder, Command::NewFolder), when(f.chosen > 0, row("Быстрый просмотр", "Quick Look", Sign::Eye, Command::Look)), Item::separator()];
                all.extend(if f.chosen > 0 { of_file(&f) } else { of_folder(&f) }.into_iter().filter(|i| !matches!(i.command, Some(Command::NewFolder | Command::Look))));
                // What was taken out above may leave a line at the beginning.
                let mut last = true;
                all.retain(|i| !(std::mem::replace(&mut last, i.is_separator()) && i.is_separator()));
                all
            }
            _ => if f.chosen > 0 { of_file(&f) } else { of_folder(&f) },
        };
        if let Some((_, r)) = self.tools().into_iter().find(|(t, _)| *t == tool) {
            self.acts.push(Act::Menu(items, r.x, r.bottom() + 6.0));
        }
    }

    /// Does what a row of a menu or a key says.
    pub fn run(&mut self, c: Command) {
        if self.options.is_some() && !matches!(c, Command::ViewOptions | Command::Manual | Command::CleanUp | Command::Sort(_) | Command::FoldersFirst
            | Command::Hidden | Command::Preview | Command::PathBar | Command::StatusBar) {
            self.toggle_options();
        }
        if !matches!(c, Command::Undo | Command::Redo) {
            self.commit_rename();
        }
        if self.on_computer() && self.drive_command(&c) {
            return;
        }
        // View changes, menu navigation and deselecting do not need a copy of every path.
        let files = match c {
            Command::Gather | Command::OpenWith | Command::OpenIn(_) | Command::Explore | Command::Info
            | Command::Twin | Command::Alias | Command::Pack | Command::Unpack | Command::Trash
            | Command::Copy | Command::Cut | Command::CopyPath => self.chosen_paths(),
            _ => Vec::new(),
        };
        let here = self.folder().to_path_buf();
        match c {
            Command::NewWindow => self.acts.push(Act::NewWindow(here)),
            Command::WindowFor(p) => self.acts.push(Act::NewWindow(p)),
            Command::Tab(what) => self.run_tab(what),
            Command::NewFolder | Command::Gather => {
                let with = if c == Command::Gather { files } else { Vec::new() };
                // In columns a chosen folder is the one on view: what is gathered goes next to the files themselves.
                let into = with.first().and_then(|f| f.parent()).map_or(here, Path::to_path_buf);
                self.end_search();
                self.acts.push(Act::Do(Job::NewFolder { into, name: t("Новая папка", "New Folder").into(), with }));
            }
            Command::Open => self.open_chosen(),
            Command::OpenWith => self.acts.extend(files.into_iter().next().map(Act::OpenWith)),
            Command::OpenIn(id) => self.acts.push(Act::OpenIn(files, id)),
            Command::GoTo => self.start_address(),
            Command::Explore => self.acts.push(Act::Explore(if files.is_empty() { vec![here] } else { files })),
            Command::Close => self.acts.push(Act::Close),
            Command::Minimize if self.full => {}
            Command::Minimize => self.acts.push(Act::Minimize),
            Command::Zoom if self.full => {}
            Command::Zoom => self.acts.push(Act::Zoom),
            Command::FullScreen => self.acts.push(Act::Full),
            Command::Put(tile) => self.acts.push(Act::Put(tile)),
            Command::PutBack => self.acts.push(Act::PutBack),
            Command::Info => self.acts.push(Act::Info(if files.is_empty() { vec![here] } else { files })),
            Command::Rename | Command::Original | Command::Keep => {
                if let [one] = self.chosen() {
                    let path = one.path.clone();
                    match c {
                        Command::Rename => self.start_rename(path),
                        Command::Original if self.ending.as_deref() == Some("lnk") => self.acts.push(Act::Original(path)),
                        Command::Keep if self.dock => self.acts.push(Act::Keep(path)),
                        _ => {}
                    }
                }
            }
            Command::Twin if !files.is_empty() => self.acts.push(Act::Do(Job::Twin(files))),
            Command::Alias if !files.is_empty() => self.acts.push(Act::Do(Job::Alias(files))),
            Command::Pack if !files.is_empty() => self.acts.push(Act::Do(Job::Pack(files))),
            Command::Unpack => self.acts.extend(files.into_iter().next().map(|f| Act::Do(Job::Unpack(f)))),
            Command::Trash if !files.is_empty() => self.acts.push(Act::Do(Job::Trash(files))),
            Command::Look => {
                self.looking = !self.looking && !self.chosen().is_empty();
                self.acts.push(Act::Look(self.looking));
                self.update_preview();
                self.dirty.tools = true;
            }
            Command::Find => self.start_search(),
            Command::Undo => self.acts.push(Act::Do(Job::Undo)),
            Command::Redo => self.acts.push(Act::Do(Job::Redo)),
            Command::Cut | Command::Copy if !files.is_empty() => {
                let moving = c == Command::Cut;
                self.set_cut(if moving { &files } else { &[] });
                self.acts.push(Act::Copy(files, moving));
            }
            Command::CopyPath => {
                let all = if files.is_empty() { vec![here] } else { files };
                self.acts.push(Act::CopyText(all.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\r\n")));
            }
            Command::Paste | Command::MoveHere => self.acts.push(Act::Paste { into: here, moving: c == Command::MoveHere }),
            Command::All => self.choose_all(),
            Command::Deselect => self.choose_none(),
            Command::Show(v) => self.set_view(v),
            Command::ViewOptions => self.toggle_options(),
            Command::Manual => self.manual(true),
            Command::CleanUp => self.manual(false),
            Command::Sort(by) => self.sort_by(by),
            Command::FoldersFirst => self.set_order(Order { folders_first: !self.prefs.order.folders_first, ..self.prefs.order }),
            Command::Hidden => self.set_order(Order { hidden: !self.prefs.order.hidden, ..self.prefs.order }),
            Command::Side => self.prefs.side_open = !self.prefs.side_open,
            Command::Preview => {
                self.prefs.preview = !self.prefs.preview;
                self.update_preview();
                self.pan_to_end();
            }
            Command::PathBar => self.prefs.path_bar = !self.prefs.path_bar,
            Command::StatusBar => self.prefs.status_bar = !self.prefs.status_bar,
            Command::TabBar if self.tab_count() == 1 => self.prefs.tab_bar = !self.prefs.tab_bar,
            Command::Toolbar => self.prefs.toolbar = !self.prefs.toolbar,
            Command::Back => self.back(),
            Command::Forward => self.forward(),
            Command::Up => self.up(),
            Command::Tag(tag) if !self.picked.is_empty() => self.acts.push(Act::Mark(self.picked.clone(), tag)),
            Command::Favorite(path, keep) => {
                if self.favorite_state(&path) == Some(!keep) {
                    self.acts.push(Act::Favorite(path, keep));
                }
            }
            Command::Go(p) => self.open_place(&p),
            _ => {}
        }
        (self.dirty.main, self.dirty.tools) = (true, true);
    }

    /// Never pass a volume or the virtual page to file commands, including
    /// late commands from a menu opened before switching tabs.
    fn drive_command(&mut self, command: &Command) -> bool {
        match command {
            Command::Open => {
                if let Some(path) = self.ready_drive().map(Path::to_owned) {
                    self.go(&path);
                } else if self.selected_drive().is_some() {
                    self.acts.push(Act::RefreshDrives);
                }
            }
            Command::RefreshDrives => self.acts.push(Act::RefreshDrives),
            Command::Deselect => self.select_drive(None, false),
            Command::CopyPath => {
                if let Some(d) = self.selected_drive() {
                    self.acts.push(Act::CopyText(d.path().to_string_lossy().into_owned()));
                }
            }
            Command::Info => {
                if let Some(path) = self.ready_drive() {
                    self.acts.push(Act::Info(vec![path.into()]));
                }
            }
            Command::NewWindow | Command::WindowFor(_) | Command::Tab(_) | Command::Close
            | Command::Minimize | Command::Zoom | Command::FullScreen | Command::Put(_) | Command::PutBack
            | Command::Go(_) | Command::GoTo | Command::Back | Command::Forward | Command::Up
            | Command::PathBar | Command::StatusBar | Command::TabBar | Command::Toolbar
            | Command::Favorite(..) | Command::Side => return false,
            _ => {}
        }
        true
    }

    /// Quick Look was closed by its own button.
    pub fn look_closed(&mut self) {
        self.looking = false;
        self.update_preview();
        self.dirty.tools = true;
    }
}
