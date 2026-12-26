//! The file manager: a window with a sidebar, a toolbar and four views of a folder.
//!
//! What it looks like was measured on frames of macOS 26 with two pixels to a point; the tests in `tests.rs` hold the
//! numbers. How the columns look is not on any of those frames: they follow the list.
//!
//! This part knows nothing of Windows. What it wants from outside it writes down as an `Act`; what comes of that
//! arrives later through `listed`, `picture`, `previewed`, `found` and `finished`, so that it never waits.

mod address;
mod arrange;
mod computer;
pub mod art;
mod draw;
pub mod entry;
mod field;
mod input;
mod look;
pub mod menus;
mod options;
mod paint;
mod scroll;
mod tabs;
mod tags;
#[cfg(test)]
mod tests;
mod tiler;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::full::Tile;
use super::motion::{Ramp, Spring};
use super::sign::Sign;
use super::t;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::Rect;
pub use arrange::Layouts;
pub use computer::{COMPUTER, Drive, DriveKind, Space, computer_address, computer_name};
pub use draw::Surface;
use entry::{Entry, Icon, Order, Sort, Stamp, found, stem_len};
use field::Field;
pub use input::{Cursor, Grip, Key, Mods, Mouse};
pub use look::{Look, LookAct};
pub use menus::Command;
pub use options::Grid;
pub use tags::{Tag, Tags};
pub use paint::{SHADOW, Shade, glass};
use scroll::Scroll;
pub use tabs::TabDo;
pub use tiler::{LINGER as GREEN_LINGER, Tiler};

/// Corners of the window, and of the sidebar in it.
pub const RADIUS: f32 = 24.0;
const SIDE_RADIUS: f32 = 17.0;
/// Room between the sidebar and the window around it.
const INSET: f32 = 8.0;
/// Width of the sidebar at first: more than the 146 points of the frames, as "Рабочий стол" would not fit in there.
const SIDE: f32 = 172.0;
const SIDE_LEAST: f32 = 120.0;
const SIDE_MOST: f32 = 320.0;
/// Rows of the sidebar: how high one is, where the first one has its middle, and how far the heading of a section is
/// from the middle of the row before and after it.
const PLACE: f32 = 32.0;
const PLACE_FIRST: f32 = 68.5;
const HEADING_AFTER: f32 = 39.5;
const HEADING_BEFORE: f32 = 24.5;
const SECTION_GAP: f32 = HEADING_AFTER + HEADING_BEFORE - PLACE;
/// The bar with the buttons; the headings of a list lie under it.
const TOOLS: f32 = 52.0;
const HEAD: f32 = 28.0;
const BUTTON: f32 = 36.0;
const PATH_BAR: f32 = 28.5;
const STATUS_BAR: f32 = 26.5;
/// A row of the list, the room above the first one, and what stays free on both sides.
const ROW: f32 = 20.0;
const ROW_TOP: f32 = 5.5;
const ROW_SIDE: f32 = 10.0;
/// A row of a column.
const LINE: f32 = 22.0;
const COLUMN: f32 = 220.0;
const COLUMN_LEAST: f32 = 110.0;
const PREVIEW: f32 = 270.0;
/// Gallery thumbnails, the gap under the strip for the scrollbar and the width of the details pane.
const THUMB: f32 = 70.0;
const STRIP: f32 = THUMB + 12.0;
const DETAILS: f32 = 228.0;
/// Size of the proxy icon while dragging a file out of any view.
const ICON: f32 = 64.0;
/// The smallest window that still has room for everything.
pub const LEAST: (f32, f32) = (480.0, 300.0);
/// The three buttons of the window: middle of the first one, and from one to the next.
const LIGHTS: (f32, f32) = (25.5, 26.0);
const LIGHT_STEP: f32 = 23.0;
const LIGHT: f32 = 14.0;

/// A new row pushes the others down in this time (scene 78).
const GROW: f32 = 0.15;
/// How long the three buttons take to fold into one (scene 149).
const FOLD: f32 = 0.2;
/// A folder that opens under something that is carried, and closes again (scene 158).
const LID: f32 = 0.33;
/// How long something has to be held over a folder before the finder goes into it.
const LINGER: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Icons,
    List,
    Columns,
    Gallery,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub label: String,
    pub sign: Sign,
    /// A disk or the bin, which stand in a section of their own.
    pub location: bool,
}

/// The bin is no folder that can be read: Windows shows it itself.
pub const TRASH: &str = "shell:RecycleBinFolder";

pub type Rows = Arc<Vec<Arc<Entry>>>;

#[derive(Clone, Debug)]
pub enum List {
    Reading,
    Ready(Rows),
    /// It cannot be read, and why.
    Closed(String),
}

/// What is known about one file: a large picture or its first lines, and some facts.
#[derive(Clone, Default)]
pub struct Preview {
    pub path: PathBuf,
    pub picture: Option<Arc<Bitmap>>,
    /// The picture shows what is in the file; otherwise it is only its icon.
    pub photo: bool,
    pub lines: Vec<String>,
    pub facts: Vec<(String, String)>,
    /// The program that opens it.
    pub app: Option<String>,
}

/// A program that opens files of some kind.
#[derive(Clone)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub icon: Option<Arc<Bitmap>>,
}

/// Work on files, all of which can be taken back.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    NewFolder { into: PathBuf, name: String, with: Vec<PathBuf> },
    Rename { path: PathBuf, name: String },
    Trash(Vec<PathBuf>),
    Copy { files: Vec<PathBuf>, into: PathBuf },
    Move { files: Vec<PathBuf>, into: PathBuf },
    Twin(Vec<PathBuf>),
    Alias(Vec<PathBuf>),
    /// Into an archive next to them, and out of one.
    Pack(Vec<PathBuf>),
    Unpack(PathBuf),
    Undo,
    Redo,
}

/// What came of a job.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// What is there now that was not before.
    pub made: Vec<PathBuf>,
    /// A new folder waits for its name.
    pub name_it: bool,
    pub trouble: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// These folders are on view: read them and tell when they change.
    Watch(Vec<PathBuf>),
    /// Request a new snapshot of drive letters and capacities.
    RefreshDrives,
    Order(Order),
    Icons(Vec<Icon>),
    Preview(PathBuf),
    /// Look for names in a folder and all that is in it; `None` stops that.
    Search(Option<(PathBuf, String)>),
    Open(Vec<PathBuf>),
    /// A path that was typed: a folder, or a file to be shown in its folder.
    GoTo(String),
    /// Which programs open files with this ending?
    Programs(String),
    /// These in the program with this id.
    OpenIn(Vec<PathBuf>, String),
    OpenWith(PathBuf),
    Explore(Vec<PathBuf>),
    Original(PathBuf),
    Keep(PathBuf),
    /// Change the shared sidebar without touching the actual directory.
    Favorite(PathBuf, bool),
    Mark(Vec<Arc<Entry>>, Option<Tag>),
    Arrange(Arc<Layouts>),
    Info(Vec<PathBuf>),
    Trash,
    Do(Job),
    /// Files for the clipboard, to be moved if the second is set.
    Copy(Vec<PathBuf>, bool),
    CopyText(String),
    Paste { into: PathBuf, moving: bool },
    /// Text from the clipboard, for the field that is being typed into.
    PasteText,
    /// A menu with its corner at a point of the window.
    Menu(Vec<super::menu::Item<Command>>, f32, f32),
    NewWindow(PathBuf),
    /// Files are being carried from here.
    Carry(Arc<[PathBuf]>),
    /// Fast look: open, or closed again.
    Look(bool),
    Grab,
    Close,
    Minimize,
    /// The room between the menu bar and the Dock, or back from there.
    Zoom,
    /// All of the display, or back from there.
    Full,
    Put(Tile),
    /// The place it had before it was put somewhere.
    PutBack,
    /// The menu under the green button, which is here on the window.
    Tiles(Rect),
}

/// One folder on view.
struct Folder {
    path: PathBuf,
    chosen: HashSet<PathBuf>,
    /// The one the arrow keys start from, and the one a range starts from.
    lead: Option<PathBuf>,
    /// A hint only. Check it against the current listing after a sort, refresh or search.
    hint: usize,
    anchor: Option<PathBuf>,
    scroll: Scroll,
    width: f32,
    /// Bring the lead into view once the folder is read.
    reveal: bool,
}

impl Folder {
    fn new(path: &Path, width: f32) -> Folder {
        Folder { path: path.into(), chosen: HashSet::new(), lead: None, hint: 0, anchor: None, scroll: Scroll::default(), width, reveal: false }
    }

    fn choose(&mut self, path: &Path) {
        self.chosen.clear();
        self.chosen.insert(path.into());
        (self.lead, self.anchor, self.reveal) = (Some(path.into()), Some(path.into()), true);
    }

    fn clear(&mut self) {
        self.chosen.clear();
        (self.lead, self.anchor) = (None, None);
    }
}

/// A place to come back to.
#[derive(Clone, Debug, PartialEq)]
struct Stop {
    base: PathBuf,
    path: PathBuf,
}

struct Row {
    depth: u8,
    entry: Arc<Entry>,
}

struct Rename {
    path: PathBuf,
    field: Field,
    place: TextPlace,
}

/// Where the text of a field is, once it has been drawn: its box, and where every letter ends.
#[derive(Default)]
struct TextPlace {
    at: Rect,
    ends: Vec<f32>,
}

struct Search {
    open: bool,
    /// The letters go into the field and not to the files.
    focus: bool,
    place: TextPlace,
    field: Field,
    width: Spring,
    /// What was found, and for which words.
    found: Option<(String, Rows)>,
}

impl Default for Search {
    fn default() -> Self {
        Search { open: false, focus: false, place: TextPlace::default(), field: Field::default(), width: Spring::at(0.0), found: None }
    }
}

/// Something that is carried over the window.
struct Drag {
    files: Arc<[PathBuf]>,
    /// It comes from this window.
    own: bool,
    /// Remember even a rejected target so a mouse move need not scan all the files again.
    over: Option<PathBuf>,
    /// None means refused, otherwise whether a drop normally moves the files.
    moves: Option<bool>,
    since: f32,
    copy: bool,
}

impl Drag {
    fn accepts(&self, into: &Path) -> Option<bool> {
        if into.as_os_str() == COMPUTER || self.files.is_empty() || self.files.iter().any(|f| into.starts_with(f)) {
            return None;
        }
        let here = self.files.iter().all(|f| f.parent() == Some(into));
        if here && !self.copy {
            return None;
        }
        let drive = into.components().next().map(|c| c.as_os_str()).unwrap_or_default();
        let same = |p: &PathBuf| p.components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(drive));
        Some(into == Path::new(TRASH) || !here && self.files.iter().all(same))
    }
}

/// Whether two paths are the same, letter by letter. The comparison of `Path` takes them apart first, which is slow for
/// thousands of files.
fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str() == b.as_os_str()
}

/// How it was left, for the next window.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub view: View,
    pub grid: Grid,
    pub order: Order,
    pub size: (f32, f32),
    pub side: f32,
    pub side_open: bool,
    pub preview: bool,
    pub path_bar: bool,
    pub status_bar: bool,
    /// Keep a tab bar even with a single tab.
    pub tab_bar: bool,
    pub toolbar: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { view: View::Columns, grid: Grid::default(), order: Order::default(), size: (920.0, 560.0), side: SIDE, side_open: true, preview: true, path_bar: true, status_bar: true, tab_bar: false, toolbar: true }
    }
}

impl Prefs {
    pub fn text(&self) -> String {
        let view = match self.view {
            View::Icons => "icons",
            View::List => "list",
            View::Columns => "columns",
            View::Gallery => "gallery",
        };
        let by = Sort::ALL.iter().position(|s| *s == self.order.by).unwrap_or(0);
        let o = self.order;
        let on = [self.side_open, self.preview, self.path_bar, self.status_bar, o.back, o.folders_first, o.hidden, self.tab_bar, self.toolbar].map(|b| if b { "1" } else { "0" }).concat();
        let g = self.grid;
        format!("view={view}\nsort={by}\nsize={}x{}\nside={}\non={on}\ngrid={},{},{},{},{}\n", self.size.0.round(), self.size.1.round(), self.side.round(), g.size, g.spacing, g.text, u8::from(g.right), g.background)
    }

    pub fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for (key, value) in text.trim_start_matches('\u{feff}').lines().filter_map(|l| l.trim().split_once('=')) {
            match key {
                "view" => p.view = [("icons", View::Icons), ("list", View::List), ("gallery", View::Gallery)].iter().find(|v| v.0 == value).map_or(View::Columns, |v| v.1),
                "grid" => p.grid = Grid::parse(value),
                "sort" => p.order.by = value.parse().ok().and_then(|i: usize| Sort::ALL.get(i)).copied().unwrap_or(Sort::Name),
                "size" => {
                    if let Some((Ok(w), Ok(h))) = value.split_once('x').map(|(w, h)| (w.parse::<f32>(), h.parse::<f32>()))
                        && w.is_finite() && h.is_finite()
                    {
                        p.size = (w.clamp(LEAST.0, 8000.0), h.clamp(LEAST.1, 8000.0));
                    }
                }
                "side" => p.side = value.parse::<f32>().ok().filter(|v| v.is_finite()).map_or(SIDE, |v| v.clamp(SIDE_LEAST, SIDE_MOST)),
                "on" => {
                    let o = &mut p.order;
                    let all = [&mut p.side_open, &mut p.preview, &mut p.path_bar, &mut p.status_bar, &mut o.back, &mut o.folders_first, &mut o.hidden, &mut p.tab_bar, &mut p.toolbar];
                    all.into_iter().zip(value.chars()).for_each(|(b, c)| *b = c == '1');
                }
                _ => {}
            }
        }
        p
    }
}

/// What has to be drawn again.
#[derive(Clone, Copy, Default)]
struct Dirty {
    side: bool,
    /// The glass of the sidebar without its rows.
    glass: bool,
    main: bool,
    tools: bool,
    lights: bool,
    all: bool,
    /// Only what is in here has moved, with nothing else on the window: a folder that is scrolled.
    part: Option<Rect>,
}

impl Dirty {
    /// Several input events or animation steps may arrive before the next WM_PAINT.
    fn include(&mut self, r: Rect) {
        if r.w > 0.0 && r.h > 0.0 {
            self.part = Some(self.part.map_or(r, |old| old.union(r)));
        }
    }
}

pub struct Finder {
    pub prefs: Prefs,
    /// The standalone Finder has no Dock to put a file on.
    pub dock: bool,
    /// The focused row of the View Options panel while it is open.
    options: Option<usize>,
    pub dark: bool,
    /// The window has the keyboard.
    active: bool,
    /// It fills the display, and whether it stands in a place it was put in.
    full: bool,
    pub placed: bool,
    /// The radius of its corners now, in points: in full screen it has none.
    round: f32,
    /// How long the pointer has been on the green button.
    linger: f32,
    pub today: Stamp,
    places: Vec<Place>,
    built_in: Vec<Place>,
    drives: Option<Arc<[Drive]>>,
    favorites: Vec<PathBuf>,
    tags: Arc<Tags>,
    layouts: Arc<Layouts>,
    free_grid: Option<arrange::Free>,
    /// Free room on the disk of the folder on view.
    pub free: Option<u64>,
    lists: HashMap<PathBuf, List>,
    columns: Vec<Folder>,
    /// The column with the keyboard.
    at: usize,
    pan: Scroll,
    tabs: tabs::Tabs,
    /// Folders that are open in the list, and the rows of the list or the grid.
    unfolded: HashSet<PathBuf>,
    rows: Vec<Row>,
    /// What is chosen, in the order it is shown. Asked for many times in every frame.
    picked: Vec<Arc<Entry>>,
    /// Cached with the selection, so asking for a menu never walks thousands of selected paths per frame.
    ending: Option<String>,
    menu_revision: u64,
    past: Vec<Stop>,
    future: Vec<Stop>,
    icons: HashMap<Icon, Arc<Bitmap>>,
    icon_bytes: usize,
    /// Only missing icons in the current viewport are sent to the background reader.
    asked: HashSet<Icon>,
    preview: Option<Preview>,
    want_preview: Option<PathBuf>,
    rename: Option<Rename>,
    address: Option<address::Address>,
    search: Search,
    /// The programs for files with an ending, the default first. Only the latest request is pending.
    programs: HashMap<String, Vec<Program>>,
    want_programs: Option<String>,
    /// A menu that waits for them, where it will be and for how long already.
    late: Option<(f32, f32, f32)>,
    drag: Option<Drag>,
    /// The folder whose lid moves, and how far it is open.
    lid: Option<(PathBuf, Ramp)>,
    /// A row that is just coming in.
    fresh: Option<(PathBuf, Ramp)>,
    /// Files that will be moved from here once they are pasted: they are pale until then.
    cut: HashSet<PathBuf>,
    side: Spring,
    side_scroll: Scroll,
    fold: Ramp,
    pointer: input::Pointer,
    /// Letters typed to find a name, and how long ago the last one was.
    typed: (String, f32),
    looking: bool,
    /// The names of what can be taken back and done again.
    pub undo: Option<String>,
    pub redo: Option<String>,
    /// How many files are on the clipboard.
    pub clip: usize,
    /// The folders that were on view last in any window, the newest first.
    recent: Vec<PathBuf>,
    /// Something that takes a while and is still being done.
    working: Option<String>,
    widths: [f32; 3],
    watched: Vec<PathBuf>,
    acts: Vec<Act>,
    dirty: Dirty,
    brush: paint::Cache,
}

impl Finder {
    pub fn new(start: &Path, prefs: Prefs) -> Finder {
        let mut f = Finder {
            dock: false,
            options: None,
            dark: false,
            active: true,
            full: false,
            placed: false,
            round: RADIUS,
            linger: 0.0,
            today: Stamp::default(),
            places: Vec::new(),
            built_in: Vec::new(),
            drives: None,
            favorites: Vec::new(),
            tags: Arc::default(),
            layouts: Arc::default(),
            free_grid: None,
            free: None,
            lists: HashMap::new(),
            columns: vec![Folder::new(start, COLUMN)],
            at: 0,
            pan: Scroll::default(),
            tabs: tabs::Tabs::new(prefs.tab_bar),
            unfolded: HashSet::new(),
            rows: Vec::new(),
            picked: Vec::new(),
            ending: None,
            menu_revision: 0,
            past: Vec::new(),
            future: Vec::new(),
            icons: HashMap::new(),
            icon_bytes: 0,
            asked: HashSet::new(),
            preview: None,
            want_preview: None,
            rename: None,
            address: None,
            search: Search::default(),
            programs: HashMap::new(),
            want_programs: None,
            late: None,
            drag: None,
            lid: None,
            fresh: None,
            cut: HashSet::new(),
            side: Spring::at(if prefs.side_open { 1.0 } else { 0.0 }),
            side_scroll: Scroll::default(),
            fold: Ramp::at(0.0),
            pointer: input::Pointer::default(),
            typed: (String::new(), 9.0),
            looking: false,
            undo: None,
            redo: None,
            clip: 0,
            recent: Vec::new(),
            working: None,
            widths: [181.0, 97.0, 121.0],
            watched: Vec::new(),
            acts: vec![Act::Order(prefs.order)],
            dirty: Dirty { all: true, ..Dirty::default() },
            brush: paint::Cache::default(),
            prefs,
        };
        f.fold = Ramp::at(if f.is_tight() { 1.0 } else { 0.0 });
        f.sync();
        f
    }

    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    pub fn size(&self) -> (f32, f32) {
        self.prefs.size
    }

    pub fn set_size(&mut self, w: f32, h: f32) {
        let size = (w.max(LEAST.0), h.max(LEAST.1));
        if size != self.prefs.size {
            self.prefs.size = size;
            if self.shape() == View::Gallery {
                self.reveal_thumbnail();
            }
            self.dirty.all = true;
            // The indicator appears when the window hides a part of the columns (scene 150).
            if self.pan_most() > 0.0 {
                self.pan.show();
            }
        }
    }

    pub fn set_active(&mut self, on: bool) {
        if self.active != on {
            self.active = on;
            self.pointer.over = None;
            self.dirty.all = true;
            if !on {
                self.commit_rename();
                self.end_address();
            }
        }
    }

    /// Whether it fills the display: then it cannot be minimized, and its green button leads back.
    pub fn set_full(&mut self, on: bool) {
        self.dirty.all |= self.full != on;
        self.full = on;
    }

    /// How much is left of its corners, from 0 to 1.
    pub fn set_corners(&mut self, part: f32) {
        // In steps that can be seen: every new one draws the whole window again.
        let round = (RADIUS * part.clamp(0.0, 1.0) * 2.0).round() * 0.5;
        self.dirty.all |= self.round != round;
        self.round = round;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_dark(&mut self, on: bool) {
        if self.dark != on {
            self.dark = on;
            (self.dirty.all, self.dirty.glass) = (true, true);
        }
    }

    /// Draw everything again, for example after the scale of the display has changed.
    pub fn refresh(&mut self) {
        (self.dirty.all, self.dirty.glass) = (true, true);
    }

    /// There are letters now that were missing before.
    pub fn fonts_changed(&mut self) {
        self.brush.forget_words();
        self.dirty.all = true;
    }

    /// The day may have changed: "today" is "yesterday" then.
    pub fn set_today(&mut self, s: Stamp) {
        let new = (s.year, s.month, s.day) != (self.today.year, self.today.month, self.today.day);
        self.today = s;
        self.dirty.main |= new;
    }

    /// The window has moved: the glass shows another part of the wallpaper.
    pub fn moved(&mut self) {
        self.dirty.glass = true;
    }

    pub fn set_recent(&mut self, recent: &[PathBuf]) {
        if self.recent != recent {
            recent.clone_into(&mut self.recent);
            self.menu_revision = self.menu_revision.wrapping_add(1);
        }
    }

    pub fn set_free(&mut self, free: Option<u64>) {
        if !self.on_computer() && self.free != free {
            self.free = free;
            if self.prefs.status_bar { self.dirty.main = true; }
        }
    }

    pub fn set_places(&mut self, places: Vec<Place>) {
        if places != self.built_in {
            self.built_in = places;
            self.rebuild_places();
        }
    }

    pub fn set_favorites(&mut self, favorites: &[PathBuf]) {
        if favorites != self.favorites {
            favorites.clone_into(&mut self.favorites);
            self.rebuild_places();
        }
    }

    /// Keep a user's folders in the first section when a drive is inserted or removed.
    fn rebuild_places(&mut self) {
        let first = self.built_in.partition_point(|p| !p.location);
        let mut places = self.built_in[..first].to_vec();
        let mut seen: HashSet<_> = self.built_in.iter().map(|p| p.path.as_os_str().to_ascii_lowercase()).collect();
        for path in &self.favorites {
            let Some(name) = path.file_name() else { continue };
            if seen.insert(path.as_os_str().to_ascii_lowercase()) {
                places.push(Place { path: path.clone(), label: name.to_string_lossy().into(), sign: Sign::Folder, location: false });
            }
        }
        let locations = &self.built_in[first..];
        let before_bin = locations.iter().position(|p| p.path.as_os_str() == TRASH).unwrap_or(locations.len());
        places.extend_from_slice(&locations[..before_bin]);
        places.extend(self.drives().iter().map(Drive::place));
        places.extend_from_slice(&locations[before_bin..]);
        if self.places != places {
            self.places = places;
            self.menu_revision = self.menu_revision.wrapping_add(1);
            self.dirty.side = true;
            self.dirty.tools = true;
        }
    }

    fn favorite_state(&self, path: &Path) -> Option<bool> {
        let matches = |p: &Path| p.as_os_str().eq_ignore_ascii_case(path.as_os_str());
        if path.as_os_str() == COMPUTER || path.file_name().is_none() || self.built_in.iter().any(|p| matches(&p.path)) {
            return None;
        }
        Some(self.favorites.iter().any(|p| matches(p)))
    }

    fn favorite_target(&self) -> Option<(PathBuf, bool)> {
        let folder = match self.chosen() {
            [one] if one.folder => one.path.as_path(),
            [] => self.folder(),
            _ => return None,
        };
        Some((folder.into(), self.favorite_state(folder)?))
    }

    // ---- what arrives from outside

    pub fn listed(&mut self, path: &Path, list: List) {
        if !self.watched.iter().any(|w| w == path) {
            return;
        }
        if let (List::Ready(rows), Some(List::Ready(old))) = (&list, self.lists.get(path)) {
            // The folder watcher also reports replacements and in-place edits. A path alone
            // does not identify a preview or a thumbnail across two such notifications.
            let there: HashMap<_, _> = rows.iter().map(|e| (&e.path, e)).collect();
            let mut lost = Vec::new();
            let mut stale = HashSet::new();
            for before in old.iter() {
                let after = there.get(&before.path);
                if after.is_none() {
                    lost.push(before.path.clone());
                }
                if after.is_none_or(|e| (e.created, e.changed, e.size, e.folder) != (before.created, before.changed, before.size, before.folder)) {
                    if self.want_preview.as_ref() == Some(&before.path) {
                        self.want_preview = None;
                        self.preview = None;
                        self.brush.forget_photo();
                    }
                    if matches!(before.icon, Icon::Own(_)) {
                        stale.insert(&before.icon);
                    }
                }
            }
            if !stale.is_empty() {
                for &icon in &stale {
                    if let Some(b) = self.icons.remove(icon) {
                        self.icon_bytes -= b.pixel_bytes();
                    }
                    // If the file was being read it must be queued again.
                    self.asked.remove(icon);
                }
                self.brush.forget_where(|i| stale.contains(i));
            }
            self.forget(&lost);
        }
        let first = matches!(self.lists.get(path), Some(List::Reading)) && path == self.folder();
        self.lists.insert(path.into(), list);
        self.renew();
        if first && !self.searching() {
            self.start_gallery();
        }
        self.dirty.main = true;
        self.update_preview();
    }

    fn forget(&mut self, lost: &[PathBuf]) {
        for p in lost {
            for f in &mut self.columns {
                f.chosen.remove(p);
                f.lead = f.lead.take().filter(|l| l != p);
                f.anchor = f.anchor.take().filter(|l| l != p);
            }
            self.unfolded.remove(p);
            if self.rename.as_ref().is_some_and(|r| r.path == *p) {
                self.rename = None;
            }
            // A folder that was on view is gone: back to the one it was in.
            if let Some(i) = self.columns.iter().position(|f| f.path == *p).filter(|i| *i > 0) {
                self.columns.truncate(i);
                self.at = self.at.min(i - 1);
                self.sync();
            }
        }
    }

    pub fn picture(&mut self, icon: Icon, b: Arc<Bitmap>) {
        self.asked.remove(&icon);
        self.icon_bytes += b.pixel_bytes();
        if let Some(old) = self.icons.insert(icon.clone(), b) {
            self.icon_bytes -= old.pixel_bytes();
            self.brush.forget_where(|i| *i == icon);
        }
        self.dirty.main = true;
    }

    pub fn previewed(&mut self, p: Preview) {
        if self.want_preview.as_ref() == Some(&p.path) {
            self.brush.forget_photo();
            self.preview = Some(p);
            self.dirty.main = true;
        }
    }

    pub fn preview(&self) -> Option<&Preview> {
        self.preview.as_ref()
    }

    pub fn found(&mut self, words: String, rows: Rows) {
        if self.search.open && self.search.field.text() == words {
            self.search.found = Some((words, rows));
            self.renew();
            self.update_preview();
            self.dirty.main = true;
        }
    }

    /// A job is done: what it made is chosen, and a new folder gets its name.
    pub fn finished(&mut self, r: Report) {
        self.dirty.main = true;
        let Some(first) = r.made.first() else { return };
        let Some(parent) = first.parent().map(Path::to_path_buf) else { return };
        let Some(i) = self.columns.iter().position(|f| f.path == parent) else { return };
        self.fresh = Some((first.clone(), Ramp::at(0.0)));
        let f = &mut self.columns[i];
        f.choose(first);
        f.chosen.extend(r.made.iter().cloned());
        self.at = i;
        self.columns.truncate(i + 1);
        self.settle();
        if r.name_it {
            self.start_rename(first.clone());
        }
    }

    pub fn set_working(&mut self, what: Option<String>) {
        self.dirty.main |= self.working != what;
        self.working = what;
    }

    pub fn paste_text(&mut self, text: &str) {
        if let Some(f) = self.typing() {
            f.insert(text);
            self.typed_into();
        }
    }

    pub fn set_cut(&mut self, files: &[PathBuf]) {
        self.cut = files.iter().cloned().collect();
        self.dirty.main = true;
    }

    // ---- where it is

    /// How it is shown now: what was found has no columns.
    pub fn shape(&self) -> View {
        if self.on_computer() { View::Icons } else if self.searching() && self.prefs.view == View::Columns { View::List } else { self.prefs.view }
    }

    fn searching(&self) -> bool {
        self.search.open && !self.search.field.is_empty()
    }

    fn current(&self) -> &Folder {
        &self.columns[self.columns.len() - 1]
    }

    /// The folder new files go into.
    pub fn folder(&self) -> &Path {
        &self.current().path
    }

    /// The folder with the keyboard: what is chosen is in there.
    fn focus(&self) -> &Folder {
        if self.shape() == View::Columns { &self.columns[self.at] } else { self.current() }
    }

    fn focus_index(&self) -> usize {
        if self.shape() == View::Columns { self.at } else { self.columns.len() - 1 }
    }

    pub fn title(&self) -> String {
        self.name_of(self.folder())
    }

    fn name_of(&self, path: &Path) -> String {
        self.name_in(&self.lists, path)
    }

    fn name_in(&self, lists: &HashMap<PathBuf, List>, path: &Path) -> String {
        if path.as_os_str() == COMPUTER { return computer_name().into(); }
        if let Some(p) = self.places.iter().find(|p| p.path == path) {
            return p.label.clone();
        }
        let rows = path.parent().and_then(|p| lists.get(p)).and_then(|l| if let List::Ready(rows) = l { Some(rows) } else { None });
        let listed = rows.and_then(|l| l.iter().find(|e| same(&e.path, path))).map(|e| e.label.clone());
        listed.unwrap_or_else(|| path.file_name().map_or_else(|| path.to_string_lossy().trim_end_matches('\\').to_string(), |n| n.to_string_lossy().into_owned()))
    }

    fn list(&self, path: &Path) -> Option<&Rows> {
        match self.lists.get(path) {
            Some(List::Ready(rows)) => Some(rows),
            _ => None,
        }
    }

    /// Number of things in the part with the keyboard, and one of them.
    fn count(&self) -> usize {
        if self.shape() == View::Columns { self.list(&self.columns[self.at].path).map_or(0, |l| l.len()) } else { self.rows.len() }
    }

    fn entry(&self, column: usize, i: usize) -> Option<&Arc<Entry>> {
        if self.shape() == View::Columns { self.list(&self.columns.get(column)?.path)?.get(i) } else { self.rows.get(i).map(|r| &r.entry) }
    }

    fn index_of(&self, column: usize, path: &Path) -> Option<usize> {
        let hint = self.columns.get(self.scroll_index(column))?.hint;
        if self.entry(column, hint).is_some_and(|e| same(&e.path, path)) {
            return Some(hint);
        }
        if self.shape() == View::Columns {
            self.list(&self.columns.get(column)?.path)?.iter().position(|e| same(&e.path, path))
        } else {
            self.rows.iter().position(|r| same(&r.entry.path, path))
        }
    }

    pub fn chosen(&self) -> &[Arc<Entry>] {
        &self.picked
    }

    /// To be called whenever something else is chosen or shown.
    fn pick(&mut self) {
        let (f, column) = (self.focus(), self.focus_index());
        self.picked = match f.chosen.len() {
            0 => Vec::new(),
            1 => f.chosen.iter().next().and_then(|p| self.index_of(column, p)).and_then(|i| self.entry(column, i)).cloned().into_iter().collect(),
            n => (0..self.count()).filter_map(|i| self.entry(column, i)).filter(|e| f.chosen.contains(&e.path)).take(n).cloned().collect(),
        };
        self.ending = self.common_ending();
        self.menu_revision = self.menu_revision.wrapping_add(1);
    }

    fn chosen_paths(&self) -> Vec<PathBuf> {
        self.picked.iter().map(|e| e.path.clone()).collect()
    }

    /// Puts the rows together again and lets go of what is not shown any more.
    fn renew(&mut self) {
        self.rows.clear();
        let mut rows = Vec::new();
        if self.searching() {
            let words = self.search.field.text();
            let all = match &self.search.found {
                Some((w, all)) if *w == words => all.iter().cloned().collect(),
                // Until the search is through, what is right here.
                _ => self.list(self.folder()).map_or(Vec::new(), |l| l.iter().filter(|e| found(&e.label, &words)).cloned().collect()),
            };
            rows.extend(all.into_iter().map(|entry| Row { depth: 0, entry }));
        } else if self.prefs.view != View::Columns {
            let folder = self.folder().to_path_buf();
            self.gather(&folder, 0, &mut rows);
        }
        self.rows = rows;
        self.rebuild_grid();
        self.pick();
        if self.columns.iter().any(|f| f.reveal) {
            self.reveal();
        }
    }

    fn gather(&self, folder: &Path, depth: u8, rows: &mut Vec<Row>) {
        for e in self.list(folder).into_iter().flat_map(|l| l.iter()) {
            rows.push(Row { depth, entry: e.clone() });
            // A folder can lead back into itself.
            if self.prefs.view == View::List && e.folder && depth < 24 && self.unfolded.contains(&e.path) {
                self.gather(&e.path, depth + 1, rows);
            }
        }
    }

    /// To be called after anything that changes which folders are on view.
    fn sync(&mut self) {
        // A virtual page has no file watcher. Sending the empty set also
        // releases the previous tab's watches after a tab exchange.
        let computer = self.on_computer();
        let mut on: Vec<PathBuf> = match self.prefs.view {
            _ if computer => Vec::new(),
            View::Columns => self.columns.iter().map(|f| f.path.clone()).collect(),
            _ => vec![self.folder().to_path_buf()],
        };
        if !computer && self.prefs.view == View::List {
            let mut open: Vec<PathBuf> = self.unfolded.iter().cloned().collect();
            open.sort();
            on.extend(open);
        }
        if computer || on != self.watched {
            self.free = None;
            if computer {
                self.options = None;
                if self.selected_drive().is_none() { self.columns[0].lead = None; }
            }
            self.lists.retain(|p, _| on.contains(p));
            for p in &on {
                self.lists.entry(p.clone()).or_insert(List::Reading);
            }
            self.watched = on.clone();
            self.acts.push(Act::Watch(on));
        }
        self.renew();
        self.update_preview();
        (self.dirty.side, self.dirty.main, self.dirty.tools) = (true, true, true);
    }

    fn update_preview(&mut self) {
        // Open With is independent of the preview pane.
        self.ask_programs();
        let visible = self.shape() == View::Gallery || self.shape() == View::Columns && self.prefs.preview;
        let want = match self.chosen() {
            [e] if self.looking || visible && !e.folder => Some(e.path.clone()),
            _ => None,
        };
        if want != self.want_preview {
            self.want_preview = want.clone();
            match want {
                // The old picture stays until the new one is there, as in Quick Look on the Mac.
                Some(p) => self.acts.push(Act::Preview(p)),
                None => {
                    self.brush.forget_photo();
                    self.preview = None;
                }
            }
        }
    }

    /// The file whose preview stands in the last column.
    fn previewing(&self) -> Option<Arc<Entry>> {
        if self.shape() != View::Columns || !self.prefs.preview {
            return None;
        }
        let one = self.chosen();
        one.first().filter(|e| one.len() == 1 && !e.folder).cloned()
    }

    // ---- going about

    fn stop(&self) -> Stop {
        Stop { base: self.columns[0].path.clone(), path: self.folder().into() }
    }

    fn remember(&mut self, stop: Stop) {
        if self.past.last() != Some(&stop) {
            self.past.push(stop);
        }
        self.future.clear();
    }

    /// Goes to a folder as from the sidebar: the columns begin with it.
    pub fn go(&mut self, path: &Path) {
        if self.folder() == path && !self.search.open {
            if self.on_computer() { self.acts.push(Act::RefreshDrives); }
            return;
        }
        let from = self.stop();
        self.show(&Stop { base: path.into(), path: path.into() });
        self.remember(from);
    }

    fn show(&mut self, s: &Stop) {
        self.pointer.soon = None;
        self.commit_rename();
        self.end_address();
        self.end_search();
        let inside = s.path.starts_with(&s.base);
        let base = if inside { &s.base } else { &s.path };
        let mut way: Vec<&Path> = s.path.ancestors().take_while(|p| p.starts_with(base)).collect();
        way.reverse();
        self.columns = way.iter().map(|p| Folder::new(p, COLUMN)).collect();
        if self.columns.is_empty() {
            self.columns.push(Folder::new(&s.path, COLUMN));
        }
        for i in 1..self.columns.len() {
            let next = self.columns[i].path.clone();
            self.columns[i - 1].choose(&next);
        }
        self.at = self.columns.len() - 1;
        self.unfolded.clear();
        self.pan = Scroll::default();
        self.sync();
        self.pan_to_end();
    }

    /// Goes into a folder that is shown.
    fn enter(&mut self, path: &Path) {
        let from = self.stop();
        if self.searching() || path.parent() != Some(self.folder()) {
            self.show(&Stop { base: path.into(), path: path.into() });
        } else {
            self.commit_rename();
            let last = self.columns.len() - 1;
            self.columns[last].choose(path);
            self.columns.push(Folder::new(path, COLUMN));
            self.at = last + 1;
            self.unfolded.clear();
            self.sync();
            self.pan_to_end();
        }
        self.remember(from);
    }

    pub fn back(&mut self) {
        if let Some(s) = self.past.pop() {
            self.future.push(self.stop());
            self.show(&s);
        }
    }

    pub fn forward(&mut self) {
        if let Some(s) = self.future.pop() {
            self.past.push(self.stop());
            self.show(&s);
        }
    }

    /// Goes to the folder this one is in, where this one is then chosen.
    pub fn up(&mut self) {
        let here = self.folder().to_path_buf();
        if self.on_computer() { return; }
        if computer::root(&here) {
            self.go(Path::new(COMPUTER));
            self.select_drive(self.drives().iter().position(|d| d.path().as_os_str().eq_ignore_ascii_case(here.as_os_str())), true);
            return;
        }
        let Some(parent) = here.parent().map(Path::to_path_buf) else { return };
        let from = self.stop();
        let base = if self.columns.len() > 1 { self.columns[0].path.clone() } else { parent.clone() };
        self.show(&Stop { base, path: parent });
        let last = self.columns.len() - 1;
        self.columns[last].choose(&here);
        // Keep the child selected without following it again. In columns
        // the parent may still be cached, in which case settle would reopen
        // the very directory we just left and add a spurious history entry.
        self.pick();
        self.reveal();
        self.update_preview();
        self.remember(from);
    }

    /// Shows files in the folder they are in.
    pub fn show_files(&mut self, files: &[PathBuf]) {
        let Some((first, folder)) = files.first().and_then(|f| f.parent().map(|p| (f, p))) else { return };
        self.go(folder);
        let last = self.columns.len() - 1;
        self.columns[last].choose(first);
        self.columns[last].chosen.extend(files.iter().filter(|f| f.parent() == Some(folder)).cloned());
        self.settle();
    }

    pub fn set_view(&mut self, v: View) {
        if !self.on_computer() && self.prefs.view != v {
            self.commit_rename();
            self.prefs.view = v;
            self.pan = Scroll::default();
            // In columns the chosen folder shows what is in it.
            self.at = self.columns.len() - 1;
            for f in &mut self.columns {
                (f.reveal, f.scroll) = (f.lead.is_some(), Scroll::default());
            }
            self.unfolded.clear();
            self.sync();
            self.start_gallery();
            self.settle();
        }
    }

    /// Pick the first item on entry, never again on a refresh after an explicit deselection.
    fn start_gallery(&mut self) {
        if self.shape() == View::Gallery && self.current().chosen.is_empty()
            && let Some(row) = self.rows.first()
        {
            let folder = self.columns.last_mut().unwrap();
            folder.choose(&row.entry.path);
            folder.hint = 0;
            self.pick();
            self.reveal();
        }
    }

    pub fn set_order(&mut self, o: Order) {
        if self.prefs.order != o {
            self.prefs.order = o;
            self.acts.push(Act::Order(o));
            (self.dirty.main, self.dirty.tools) = (true, true);
        }
    }

    /// Sorts by this; by the same once more turns the order round.
    fn sort_by(&mut self, by: Sort) {
        let o = self.prefs.order;
        let manual = self.free_grid.is_some();
        self.manual(false);
        self.set_order(Order { by, back: !manual && o.by == by && !o.back, ..o });
    }

    // ---- choosing

    /// After something was chosen: a folder in a column opens in the next one, a file shows its preview.
    fn settle(&mut self) {
        self.pick();
        if self.shape() == View::Columns {
            let before = self.columns.last().map(|f| f.path.clone());
            let stop = self.stop();
            let one = self.chosen();
            let next = one.first().filter(|e| one.len() == 1 && e.folder).map(|e| e.path.clone());
            let keep = self.columns.get(self.at + 1).is_some_and(|c| Some(&c.path) == next.as_ref());
            // What is chosen further to the right belongs to a folder that is not on the way any more.
            self.columns.truncate(self.at + if keep { 2 } else { 1 });
            if keep {
                self.columns[self.at + 1].clear();
            } else if let Some(p) = &next {
                self.columns.push(Folder::new(p, COLUMN));
            }
            if self.columns.last().map(|f| &f.path) != before.as_ref() {
                self.sync();
                self.remember(stop);
            }
            self.pan_to_end();
        }
        self.reveal();
        self.update_preview();
        self.dirty.main = true;
        self.dirty.tools = true;
    }

    /// Chooses one, or with `extend` all from the last one on, or with `toggle` one more or less.
    fn choose(&mut self, column: usize, i: usize, extend: bool, toggle: bool) {
        let Some(path) = self.entry(column, i).map(|e| e.path.clone()) else { return };
        self.at = if self.shape() == View::Columns { column } else { self.columns.len() - 1 };
        let folder = self.focus_index();
        let from = self.columns[folder].anchor.as_ref().filter(|_| extend).and_then(|a| self.index_of(column, a));
        let range: Vec<PathBuf> = match from {
            Some(a) => (a.min(i)..=a.max(i)).filter_map(|j| self.entry(column, j)).map(|e| e.path.clone()).collect(),
            None => Vec::new(),
        };
        let f = &mut self.columns[folder];
        f.hint = i;
        if !range.is_empty() {
            f.chosen = range.into_iter().collect();
            (f.lead, f.reveal) = (Some(path), true);
        } else if toggle {
            if !f.chosen.remove(&path) {
                f.chosen.insert(path.clone());
            }
            (f.lead, f.anchor, f.reveal) = (Some(path.clone()), Some(path), true);
        } else {
            f.choose(&path);
        }
        self.settle();
    }

    fn choose_none(&mut self) {
        let i = self.focus_index();
        if !self.columns[i].chosen.is_empty() {
            self.columns[i].clear();
            self.settle();
        }
    }

    pub fn choose_all(&mut self) {
        let column = self.focus_index();
        let all: HashSet<PathBuf> = (0..self.count()).filter_map(|i| self.entry(column, i)).map(|e| e.path.clone()).collect();
        self.columns[column].chosen = all;
        self.settle();
    }

    /// Opens what is chosen: one folder here, everything else in its program.
    fn open_chosen(&mut self) {
        let all = self.picked.clone();
        match all.as_slice() {
            [] => {}
            [e] if e.folder => {
                let p = e.path.clone();
                if self.shape() == View::Columns {
                    self.key(Key::Right, Mods::default());
                } else {
                    self.enter(&p);
                }
            }
            _ => {
                let (folders, files): (Vec<_>, Vec<_>) = all.iter().partition(|e| e.folder);
                self.acts.extend(folders.iter().map(|e| Act::NewWindow(e.path.clone())));
                if !files.is_empty() {
                    self.acts.push(Act::Open(files.iter().map(|e| e.path.clone()).collect()));
                }
            }
        }
    }

    // ---- names and words

    fn start_rename(&mut self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        // Disks have no name of this kind.
        let Some(name) = name else { return };
        let chosen = if self.chosen().first().is_some_and(|e| e.folder) { name.len() } else { stem_len(&name) };
        self.rename = Some(Rename { path, field: Field::new(&name, chosen), place: TextPlace::default() });
        self.dirty.main = true;
    }

    /// Takes the new name if there is one.
    fn commit_rename(&mut self) {
        let Some(r) = self.rename.take() else { return };
        let (old, new) = (r.path.file_name().map(|n| n.to_string_lossy().into_owned()), r.field.text());
        let new = new.trim().trim_end_matches('.').to_string();
        if !new.is_empty() && Some(&new) != old.as_ref() {
            self.acts.push(Act::Do(Job::Rename { path: r.path, name: new }));
        }
        self.dirty.main = true;
    }

    /// The field that takes the letters now.
    fn typing(&mut self) -> Option<&mut Field> {
        let first = self.rename.as_mut().map(|r| &mut r.field).or(self.address.as_mut().map(|a| &mut a.field));
        first.or_else(|| Some(&mut self.search).filter(|s| s.open && s.focus).map(|s| &mut s.field))
    }

    /// Something was typed or removed.
    fn typed_into(&mut self) {
        self.dirty.main = true;
        if self.rename.is_none() && self.address.is_none() && self.search.open {
            self.dirty.tools = true;
            let words = self.search.field.text();
            if self.search.found.as_ref().is_none_or(|f| f.0 != words) {
                let ask = (!words.trim().is_empty()).then(|| (self.folder().to_path_buf(), words));
                self.acts.push(Act::Search(ask));
                let last = self.columns.len() - 1;
                (self.at, self.columns[last].scroll) = (last, Scroll::default());
                self.columns[last].clear();
                self.renew();
                self.update_preview();
            }
        }
    }

    pub fn start_search(&mut self) {
        if self.on_computer() { return; }
        self.commit_rename();
        self.end_address();
        (self.search.open, self.search.focus) = (true, true);
        self.search.field.select_all();
        self.dirty.tools = true;
    }

    fn end_search(&mut self) {
        if self.search.open {
            (self.search.open, self.search.field, self.search.found) = (false, Field::default(), None);
            self.renew();
            self.update_preview();
            self.acts.push(Act::Search(None));
            (self.dirty.main, self.dirty.tools) = (true, true);
        }
    }

    /// Marks where something that is carried would be put down now.
    fn target(&mut self, x: f32, y: f32) {
        let Some(d) = self.drag.as_ref() else { return };
        let spot = self.spot(x, y);
        self.pointer.over = Some(spot);
        let over = self.drop_target(spot, x);
        if d.over.as_deref() == over {
            return;
        }
        let moves = over.and_then(|path| d.accepts(path));
        let path = over.map(Path::to_path_buf);
        if let Some(d) = &mut self.drag {
            if moves.is_some() || d.moves.is_some() {
                (self.dirty.main, self.dirty.side) = (true, true);
            }
            (d.over, d.moves, d.since) = (path, moves, 0.0);
        }
    }

    fn pan_changed(&mut self) {
        if self.shape() == View::Gallery && self.band().is_none() {
            let b = self.body();
            self.dirty.include(Rect::new(b.x, b.bottom() - STRIP, b.w, STRIP));
        } else {
            self.dirty.main = true;
        }
    }

    // ---- time

    /// Moves everything on. Returns whether another frame is needed.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut busy = false;
        let tight = self.is_tight();
        let side = if self.prefs.side_open { 1.0 } else { 0.0 };
        if self.side.value != side {
            self.side.step(side, 0.28, dt);
            (self.dirty.all, busy) = (true, true);
        }
        if self.fold.step(tight, FOLD, dt) {
            (self.dirty.tools, self.dirty.main, busy) = (true, true, true);
        }
        let wide = if self.search.open { 1.0 } else { 0.0 };
        if self.search.width.value != wide {
            self.search.width.step(wide, 0.26, dt);
            (self.dirty.tools, self.dirty.main, busy) = (true, true, true);
        }
        let (rolls, slides) = self.step_tabs(dt);
        self.dirty.tools |= slides;
        busy |= slides;
        let most = self.pan_most();
        let mut moved = rolls;
        if self.pan.step(dt, most) {
            self.pan_changed();
        }
        for i in 0..self.columns.len() {
            let most = self.scroll_most(i);
            if self.columns[i].scroll.step(dt, most) {
                let b = self.body();
                let r = if self.shape() == View::Columns { self.column_rects()[i] } else { b };
                // With the files that shine through under the buttons.
                let (x0, x1) = (r.x.max(b.x), r.right().min(b.right()));
                self.dirty.include(Rect::new(x0, 0.0, x1 - x0, b.bottom()));
            }
        }
        let most = self.side_most();
        self.dirty.side |= self.side_scroll.step(dt, most);
        let waits = self.pan.waits() || self.side_scroll.waits() || self.columns.iter().any(|f| f.scroll.waits());
        if let Some((_, r)) = &mut self.fresh {
            moved = true;
            if !r.step(true, GROW, dt) {
                self.fresh = None;
            }
        }
        moved |= self.step_lid(dt);
        self.typed.1 += dt;
        self.step_hold(dt);
        busy |= self.step_green(dt);
        let blinks = self.active && self.blink(dt);
        busy |= self.step_late(dt);
        self.dirty.main |= moved;
        let d = self.dirty;
        busy | moved | waits | d.part.is_some() | blinks | self.pointer.waits() | self.drag.is_some() | d.all | d.main | d.side | d.tools | d.glass | d.lights
    }

    /// Moves the caret on, if there is one. Returns whether it is just fading or coming back.
    fn blink(&mut self, dt: f32) -> bool {
        let Some((new, rests)) = self.typing().map(|f| (f.step(dt), f.rests())) else { return false };
        if new {
            // The caret of the search is drawn with the buttons.
            self.dirty.tools |= self.rename.is_none();
            self.dirty.main = true;
        }
        rests == 0.0
    }

    /// For how many seconds nothing happens but that the caret stands still, if there is one.
    pub fn naps(&mut self) -> Option<f32> {
        let active = self.active;
        self.typing().filter(|_| active).map(|f| f.rests())
    }

    /// So much time has passed meanwhile, in which there was no frame.
    pub fn slept(&mut self, seconds: f32) {
        if self.active {
            self.blink(seconds);
        }
    }

    /// Asks for the menu under the green button once the pointer has rested there long enough.
    fn step_green(&mut self, dt: f32) -> bool {
        if self.full || !self.pointer.rests_on(input::Spot::Light(2)) {
            self.linger = 0.0;
            return false;
        }
        let before = self.linger;
        self.linger += dt;
        if before < tiler::LINGER && self.linger >= tiler::LINGER {
            self.acts.push(Act::Tiles(self.light_rect(2)));
        }
        self.linger < tiler::LINGER
    }

    fn step_lid(&mut self, dt: f32) -> bool {
        let over = self.drag.as_ref().filter(|d| d.moves.is_some()).and_then(|d| d.over.as_ref());
        if self.lid.is_none() {
            self.lid = over.cloned().map(|p| (p, Ramp::at(0.0)));
        }
        let Some((path, r)) = &mut self.lid else { return false };
        let opens = over == Some(path);
        let moved = r.step(opens, LID, dt);
        if !opens && !moved {
            self.lid = None;
        }
        if let Some(d) = self.drag.as_mut().filter(|d| d.moves.is_some())
            && let Some(p) = &d.over
        {
            d.since += dt;
            if d.since > LINGER && p != &self.columns[self.columns.len() - 1].path && p != Path::new(TRASH) {
                d.since = f32::NEG_INFINITY;
                let path = p.clone();
                match self.pointer.over_tab() {
                    Some(i) => self.select_tab(i),
                    None => self.go(&path),
                }
            }
        }
        moved
    }

    // ---- the sizes of things

    /// Honour the same limit as a dragged divider after the window becomes
    /// narrower. Keep the saved width for when there is room again.
    fn side_width(&self) -> f32 {
        self.prefs.side.min(self.prefs.size.0 * 0.5)
    }

    /// Width of the sidebar with the room around it; less while it slides away.
    fn left(&self) -> f32 {
        (INSET + self.side_width()) * self.side.value
    }

    fn side_rect(&self) -> Rect {
        Rect::new(self.left() - self.side_width(), INSET, self.side_width(), self.prefs.size.1 - 2.0 * INSET)
    }

    /// Favorites always precede locations. Neither moving the mouse nor measuring
    /// the scrollbar needs a temporary list of rectangles, even with many favorites.
    fn place_rect(&self, i: usize) -> Rect {
        let side = self.side_rect();
        let gap = if self.places[0].location == self.places[i].location { 0.0 } else { SECTION_GAP };
        let y = PLACE_FIRST + HEADING_BEFORE + (i as f32 - 0.5) * PLACE + gap - self.side_scroll.at();
        Rect::new(side.x + 9.0, y, side.w - 18.0, PLACE)
    }

    fn place_at(&self, x: f32, y: f32) -> Option<usize> {
        if y <= TOOLS - 6.0 {
            return None;
        }
        let offset = y + self.side_scroll.at() - (PLACE_FIRST + HEADING_BEFORE - PLACE * 0.5);
        [0.0, SECTION_GAP].into_iter().map(|gap| ((offset - gap) / PLACE) as usize)
            .find(|&i| i < self.places.len() && self.place_rect(i).contains(x, y))
    }

    fn side_most(&self) -> f32 {
        let n = self.places.len();
        if n == 0 {
            return 0.0;
        }
        let end = self.place_rect(n - 1).bottom() + self.side_scroll.at();
        (end + 6.0 - self.side_rect().bottom()).max(0.0)
    }

    fn foot(&self) -> f32 {
        (if self.has_path_bar() { PATH_BAR } else { 0.0 }) + if self.prefs.status_bar { STATUS_BAR } else { 0.0 }
    }

    /// Where the files are.
    fn body(&self) -> Rect {
        let (left, top) = (self.left(), self.top() + if self.shape() == View::List { HEAD } else { 0.0 });
        Rect::new(left, top, self.prefs.size.0 - left, (self.prefs.size.1 - top - self.foot()).max(0.0))
    }

    /// Too narrow for all buttons. What the search takes up is not there for them either.
    fn is_tight(&self) -> bool {
        self.room() < 575.0
    }

    fn room(&self) -> f32 {
        self.prefs.size.0 - self.left() - self.search.width.value * (paint::SEARCH - BUTTON)
    }

    fn column_rects(&self) -> Vec<Rect> {
        let b = self.body();
        let mut x = b.x - self.pan.at();
        self.columns
            .iter()
            .map(|f| {
                x += f.width;
                Rect::new(x - f.width, b.y, f.width, b.h)
            })
            .collect()
    }

    fn preview_rect(&self) -> Option<Rect> {
        self.previewing()?;
        let (b, last) = (self.body(), self.column_rects().last().map_or(0.0, |r| r.right()));
        Some(Rect::new(last, b.y, (b.right() - last).max(PREVIEW), b.h))
    }

    /// The upper part of Gallery is independent of the scrolling strip. In a narrow window
    /// the facts make way for the picture. The caption always remains available for renaming.
    fn gallery(&self) -> (Rect, Option<Rect>) {
        let r = self.body();
        let info = if self.prefs.preview && r.w >= 630.0 && r.h >= 280.0 { DETAILS } else { 0.0 };
        let main = Rect::new(r.x, r.y, r.w - info, (r.h - STRIP).max(0.0));
        (main, (info > 0.0).then(|| Rect::new(main.right(), r.y, info, main.h)))
    }

    fn pan_most(&self) -> f32 {
        if let Some(grid) = &self.free_grid {
            return (grid.width * self.metrics().width + 2.0 * ROW_SIDE - self.body().w).max(0.0);
        }
        if self.shape() == View::Gallery {
            return (self.rows.len() as f32 * THUMB + 2.0 * ROW_SIDE - self.body().w).max(0.0);
        }
        if self.shape() != View::Columns {
            return 0.0;
        }
        let all: f32 = self.columns.iter().map(|f| f.width).sum::<f32>() + if self.previewing().is_some() { PREVIEW } else { 0.0 };
        (all - self.body().w).max(0.0)
    }

    fn pan_to_end(&mut self) {
        if self.shape() != View::Columns {
            return;
        }
        let most = self.pan_most();
        self.pan.aim(most, most);
    }

    fn per_row(&self) -> usize {
        if let Some(grid) = &self.free_grid { return grid.columns; }
        (((self.body().w - 2.0 * ROW_SIDE) / self.metrics().width) as usize).max(1)
    }

    /// Height of everything in a folder.
    fn length(&self, column: usize) -> f32 {
        if self.on_computer() { return self.cards().height(); }
        match self.shape() {
            View::Icons => self.free_grid.as_ref().map_or_else(|| self.rows.len().div_ceil(self.per_row()) as f32, |g| g.height) * self.metrics().height + 12.0,
            View::Gallery => 0.0,
            View::List => self.rows.len() as f32 * ROW + 2.0 * ROW_TOP,
            View::Columns => self.list(&self.columns[column].path).map_or(0, |l| l.len()) as f32 * LINE + 2.0 * ROW_TOP,
        }
    }

    fn scroll_most(&self, column: usize) -> f32 {
        (self.length(column) - self.body().h).max(0.0)
    }

    /// Where something is on the window.
    fn cell(&self, column: usize, i: usize) -> Rect {
        let b = self.body();
        let y = b.y - self.columns[self.scroll_index(column)].scroll.at();
        match self.shape() {
            View::Icons => {
                let (n, m) = (self.per_row(), self.metrics());
                let (u, v) = self.free_grid.as_ref().and_then(|g| g.at(i)).unwrap_or_else(|| ((i % n) as f32, (i / n) as f32));
                Rect::new(b.x + ROW_SIDE + u * m.width - self.band_offset(), y + v * m.height, m.width, m.height)
            }
            View::Gallery => {
                let x = ((b.w - self.rows.len() as f32 * THUMB) * 0.5).max(ROW_SIDE);
                Rect::new(b.x + x + i as f32 * THUMB - self.pan.at(), b.bottom() - STRIP, THUMB, THUMB)
            }
            View::List => Rect::new(b.x + ROW_SIDE, y + ROW_TOP + i as f32 * ROW, b.w - 2.0 * ROW_SIDE, ROW),
            View::Columns => {
                let r = self.column_rects()[column];
                Rect::new(r.x + 5.0, y + ROW_TOP + i as f32 * LINE, r.w - 10.0, LINE)
            }
        }
    }

    /// The icon of the file that was chosen last, on the window: Quick Look comes out of it.
    pub fn lead_rect(&self) -> Option<Rect> {
        let column = self.focus_index();
        let r = self.cell(column, self.index_of(column, self.focus().lead.as_ref()?)?);
        Some(match self.shape() {
            View::Gallery => r.grow(-8.0),
            View::Icons => self.metrics().icon(r),
            _ => Rect::new(r.x + 16.0, r.y + 2.0, 16.0, 16.0),
        })
    }

    fn scroll_index(&self, column: usize) -> usize {
        if self.shape() == View::Columns { column.min(self.columns.len() - 1) } else { self.columns.len() - 1 }
    }

    /// Brings what was chosen last into view, once it is known where it is.
    fn reveal(&mut self) {
        if self.shape() == View::Gallery {
            self.reveal_thumbnail();
            return;
        }
        let h = self.body().h;
        for i in 0..self.columns.len() {
            if !self.columns[i].reveal {
                continue;
            }
            let Some(at) = self.columns[i].lead.clone().and_then(|l| self.index_of(i, &l)) else { continue };
            self.columns[i].reveal = false;
            let (r, most, top) = (self.cell(i, at), self.scroll_most(i), self.body().y);
            if self.free_grid.is_some() {
                let b = self.body();
                let left = r.x - b.x + self.pan.at();
                let right = left + r.w;
                if left < self.pan.goal() {
                    self.pan.aim(left - ROW_SIDE, self.pan_most());
                } else if right > self.pan.goal() + b.w {
                    self.pan.aim(right + ROW_SIDE - b.w, self.pan_most());
                }
            }
            let s = &mut self.columns[i].scroll;
            let (y0, y1) = (r.y - top + s.at() - ROW_TOP, r.bottom() - top + s.at() + ROW_TOP);
            if y0 < s.goal() {
                s.aim(y0, most);
            } else if y1 > s.goal() + h {
                s.aim(y1 - h, most);
            }
        }
    }

    fn reveal_thumbnail(&mut self) {
        let i = self.focus_index();
        let Some(at) = self.current().lead.as_ref().and_then(|path| self.index_of(i, path)) else { return };
        self.columns[i].reveal = false;
        let (w, most) = (self.body().w, self.pan_most());
        let left = at as f32 * THUMB;
        let right = left + THUMB + 2.0 * ROW_SIDE;
        if left < self.pan.goal() {
            self.pan.aim(left, most);
        } else if right > self.pan.goal() + w {
            self.pan.aim(right - w, most);
        }
    }

    /// The line at the lower edge.
    fn status(&self) -> String {
        if let Some(w) = &self.working {
            return w.clone();
        }
        if self.on_computer() { return self.computer_status(); }
        let (n, chosen) = (self.count(), self.focus().chosen.len());
        let mut s = match (self.lists.get(self.folder()), chosen) {
            (Some(List::Reading), _) if n == 0 => return String::new(),
            (_, 0) => entry::items_text(n),
            _ => format!("{} {chosen} {} {n}", t("Выбрано", "Selected"), t("из", "of")),
        };
        if let Some(free) = self.free {
            s += &format!(", {} {}", t("доступно", "available"), computer::capacity(free));
        }
        s
    }
}
