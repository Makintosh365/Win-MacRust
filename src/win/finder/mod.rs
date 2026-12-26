//! The finder on Windows. All of its windows live on one thread of their own: the Dock and the menu bar never wait for
//! it, nor it for them. Reading folders, icons and work on files have further threads.

pub(super) mod clip;
mod com;
mod drives;
mod frame;
mod instead;
mod jobs;
pub(super) mod pictures;
mod reader;
pub(super) mod service;
mod taskbar;
pub(super) mod tiles;
mod zip;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, MonitorFromWindow};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId, INFINITE};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use super::popup::Popup;
use super::window::{self, Layer};
use super::{actions, beat, config, full, genie, snap, split, system};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::{Backdrop, Pane};
use crate::gfx::text::Text;
use crate::ui::bar::{self, Part};
use crate::ui::finder::menus::{self, Facts};
use crate::ui::finder::{self as ui, Act, Command, Cursor, Finder, Grip, Job, Key, Look, Mods, Mouse, Prefs, Report, Shade};
use crate::ui::finder::{LEAST, LookAct};
use crate::ui::full::{Choice, Flight, Group, Tile, Way};
use crate::ui::menu::Item;
use crate::ui::snap::Release;
use crate::ui::t;
use clip::{Carried, Delivery};
use frame::{Happening, Sheet};
use jobs::Diary;
use pictures::Pictures;
use reader::Reader;
use tiles::Tiles;

pub use frame::CLASS_NAME;

/// The folders that Windows gives every user, and the disks.
pub fn places() -> Vec<ui::Place> {
    let mut all = reader::find_places();
    let before_bin = all.len().saturating_sub(1);
    all.splice(before_bin..before_bin, drives::roots().map(|d| d.place()));
    all
}

pub fn downloads() -> Option<PathBuf> {
    reader::known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads)
}

/// Whether a window is one of the finder and not of the Explorer, which share their place in the Dock.
pub fn is_own(window: isize) -> bool {
    super::apps::class_of(HWND(window as *mut _)) == CLASS_NAME
}

/// How far the wallpaper is blurred behind the sidebar, in points.
const BLUR: f32 = 30.0;

enum Ask {
    /// A window for this folder, or for the user's own one.
    Open(Option<PathBuf>),
    /// The folder a file is in, with the file chosen.
    Show(PathBuf),
    /// A window will be wanted in a moment.
    Warm,
    /// A folder that was opened in the Explorer, or where that begins. The answer is the window that shows it. After
    /// that time nobody waits for it any more, and the Explorer keeps the folder.
    Instead(Option<PathBuf>, Sender<isize>, Instant),
    /// These are chosen there.
    Choice(isize, Vec<PathBuf>),
    Front(isize),
    Run(Command),
    /// What was chosen for the window in front, in the menu bar.
    Choose(Choice),
    /// How many pixels of the menu bar are to be seen now over a window in full screen, on the display that begins there.
    Bar((i32, i32), i32),
    /// The Dock has done something that can be taken back.
    Diary,
}

/// What the threads that help have to say, and to which window.
enum News {
    Read(isize, reader::Tell),
    Drive(ui::Drive),
    Picture(pictures::Tell),
    Done(isize, Report, Option<Vec<PathBuf>>),
    Problem(isize, String),
    /// A font for letters that Inter does not have.
    Font(Vec<u8>),
    /// A shortcut led to this folder.
    Go(isize, PathBuf),
    /// A path that was typed is that of a file.
    Show(isize, PathBuf),
    /// The wallpaper, and what it is known by. Nothing when it is still the same.
    Paper(Option<(PaperKey, Backdrop)>),
}

/// The name of the picture and the size it was made for.
type PaperKey = (String, i32, i32);

/// What the menu bar has to know of the window in front.
#[derive(Default)]
struct Shared {
    front: Option<(isize, Arc<Facts>)>,
}

/// The way to the thread of the finder.
#[derive(Clone)]
struct Line {
    ask: Sender<Ask>,
    /// The thread, once it can be woken.
    thread: u32,
}

impl Line {
    fn send(&self, a: Ask) {
        if self.ask.send(a).is_ok() {
            let _ = unsafe { PostThreadMessageW(self.thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl instead::Host for Line {
    fn warm(&self) {
        self.send(Ask::Warm);
    }

    fn show(&self, folder: Option<PathBuf>) -> Option<isize> {
        const PATIENCE: Duration = Duration::from_secs(2);
        let (answer, shown) = channel();
        self.send(Ask::Instead(folder, answer, Instant::now() + PATIENCE));
        shown.recv_timeout(PATIENCE).ok()
    }

    fn choose(&self, window: isize, files: Vec<PathBuf>) {
        self.send(Ask::Choice(window, files));
    }

    fn front(&self, window: isize) {
        self.send(Ask::Front(window));
    }
}

/// The way to the finder for the rest of Orchard.
pub struct Link {
    line: Line,
    shared: Arc<Mutex<Shared>>,
    /// Puts the finder in the place of new windows of the Explorer.
    _instead: Option<instead::Watch>,
}

impl Link {
    /// Starts the thread. It sleeps until a window is wanted. With `genie` its windows fly into the Dock.
    pub fn start(genie: Option<genie::Hand>, post: Sender<super::worker::News>, dock: isize, writer: config::FinderWriter) -> Option<Link> {
        let (ask, asked) = channel();
        let (ready, started) = channel();
        let (watch, watching) = channel();
        let shared = Arc::<Mutex<Shared>>::default();
        let own = shared.clone();
        std::thread::Builder::new()
            .name("finder".into())
            .spawn(move || {
                unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    let _ = OleInitialize(None);
                    // The queue has to be there before anybody posts to it.
                    let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                    let _ = ready.send(GetCurrentThreadId());
                }
                let mut desk = Desk::new(own);
                desk.genie = genie;
                desk.writer = writer;
                desk.dock = Some((post, dock));
                let desktop = if watching.recv() == Ok(true) { service::Control::desktop() } else { None };
                desk.run_with(&asked, false, desktop);
            })
            .ok()?;
        let line = Line { ask, thread: started.recv().ok()? };
        let _instead = instead::Watch::start(line.clone());
        let _ = watch.send(_instead.is_some());
        Some(Link { line, shared, _instead })
    }

    fn send(&self, a: Ask) {
        self.line.send(a);
    }

    pub fn open(&self, folder: Option<PathBuf>) {
        let folder = folder.or_else(|| service::running().then(|| ui::COMPUTER.into()));
        self.send(Ask::Open(folder));
    }

    /// A folder opens here and anything else with its program. The disk that says which it is may take its time.
    pub fn open_any(&self, path: PathBuf) {
        let line = self.line.clone();
        aside(move || if path.is_dir() { line.send(Ask::Open(Some(path))) } else { actions::open(path.to_string_lossy()) });
    }

    pub fn show(&self, file: PathBuf) {
        self.send(Ask::Show(file));
    }

    pub fn run(&self, c: Command) {
        self.send(Ask::Run(c));
    }

    pub fn choose(&self, c: Choice) {
        self.send(Ask::Choose(c));
    }

    /// The menu bar of the display that begins at a place has come down so far, in pixels: a window in full screen there
    /// makes way for it.
    pub fn make_way(&self, display: (i32, i32), bar: i32) {
        self.send(Ask::Bar(display, bar));
    }

    /// Something was done with `work`, which the menus have to know.
    pub fn read_diary(&self) {
        self.send(Ask::Diary);
    }

    fn facts(&self, front: isize) -> Option<Arc<Facts>> {
        let shared = self.shared.lock().ok()?;
        shared.front.as_ref().filter(|f| f.0 == front).map(|f| f.1.clone())
    }

    /// Build menus after letting go of the lock. The Finder remains responsive while the bar is in use.
    pub fn placing(&self, front: isize) -> Option<Vec<Item<Command>>> {
        self.facts(front).map(|f| menus::placing(&f))
    }

    pub fn menu(&self, part: Part, front: isize) -> Option<Vec<Item<Command>>> {
        let facts = self.facts(front)?;
        Some(match part {
            Part::File => menus::file(&facts),
            Part::Edit => menus::edit(&facts),
            Part::View => menus::view(&facts),
            Part::Go => menus::go(&facts),
            _ => return None,
        })
    }
}

/// The finder without the rest of Orchard: the taskbar and the desktop stay as they are.
pub fn alone(folder: Option<PathBuf>) {
    let (ask, asked) = channel();
    let _ = unsafe { OleInitialize(None) };
    let folder = folder.map(|p| {
        if p.to_str().is_some_and(ui::computer_address) { PathBuf::from(ui::COMPUTER) } else { p }
    });
    if folder.as_deref().is_none_or(|p| p == Path::new(ui::COMPUTER)) && service::open_if_running() {
        return;
    }
    let _ = ask.send(Ask::Open(folder));
    let pen = config::Pen::new();
    let mut desk = Desk::new(Arc::default());
    desk.writer = pen.finder();
    desk.run(&asked, true);
}

/// What can be taken back belongs to all windows together.
static DIARY: LazyLock<Arc<Mutex<Diary>>> = LazyLock::new(Arc::default);

/// Work on files for the Dock, which the finder can take back like its own. It takes its time.
pub fn work(owner: isize, job: Job) -> Report {
    jobs::run(job, jobs::Desk { owner, silent: false }, &DIARY)
}

/// A path without the prefix Windows puts before one that it has worked out.
fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match (s.strip_prefix("\\\\?\\UNC\\"), s.strip_prefix("\\\\?\\")) {
        (Some(share), _) => format!("\\\\{share}").into(),
        (None, Some(rest)) => rest.into(),
        _ => p.into(),
    }
}

/// Runs something that shows a window of Windows or takes its time.
fn aside(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        f();
    });
}

/// The display a window is on: its corner and size, the part without the bar and the Dock, and its pixels to a point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Display {
    all: RECT,
    work: RECT,
    k: f32,
}

impl Display {
    fn of(m: HMONITOR) -> Display {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (96, 96);
        unsafe {
            if !GetMonitorInfoW(m, &mut info).as_bool() {
                (info.rcMonitor, info.rcWork) = (RECT { left: 0, top: 0, right: 1280, bottom: 720 }, RECT { left: 0, top: 0, right: 1280, bottom: 720 });
            }
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        }
        Display { all: info.rcMonitor, work: info.rcWork, k: (x as f32 / 96.0).max(0.5) }
    }

    fn at_pointer() -> Display {
        // In a test the user may move the mouse to another display in the middle of it.
        let at = if cfg!(test) { POINT::default() } else { pointer() };
        Display::of(unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) })
    }


    fn size(&self) -> (f32, f32) {
        ((self.all.right - self.all.left) as f32 / self.k, (self.all.bottom - self.all.top) as f32 / self.k)
    }
}

fn area(r: RECT) -> Rect {
    Rect::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

/// Where a window is: its corner on the desktop and its size, in pixels.
type Stand = ((i32, i32), (i32, i32));

fn stand_of(r: Rect) -> Stand {
    let (x, y) = (r.x.round() as i32, r.y.round() as i32);
    ((x, y), (r.right().round() as i32 - x, r.bottom().round() as i32 - y))
}

fn rect_of(((x, y), (w, h)): Stand) -> Rect {
    Rect::new(x as f32, y as f32, w as f32, h as f32)
}

/// How much of a window is on a display, from 0 to 1.
fn share(((x, y), (w, h)): Stand, on: RECT) -> f32 {
    let part = |a: i32, len: i32, from: i32, to: i32| ((a + len).min(to) - a.max(from)).max(0) as f32 / len.max(1) as f32;
    part(x, w, on.left, on.right) * part(y, h, on.top, on.bottom)
}

fn pointer() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

/// The window is being moved or made larger: where the pointer and the window were at the beginning.
struct Grab {
    from: POINT,
    at: (i32, i32),
    size: (i32, i32),
    grip: Option<Grip>,
}

struct Ghost {
    layer: Layer,
    canvas: Canvas,
}

struct OpenLook {
    look: Look,
    layer: Layer,
    pane: Pane,
    canvas: Canvas,
    path: PathBuf,
    display: Display,
    grab: Option<(POINT, Rect)>,
}

struct Window {
    /// Pictures may arrive after the file changed or the window handle was reused.
    icon_request: u64,
    preview_request: u64,
    f: Finder,
    // These properties must be released before the window is destroyed.
    fullscreen: Option<taskbar::Fullscreen>,
    _relaunch: Option<taskbar::Relaunch>,
    sheet: Sheet,
    shadow: Sheet,
    shade: Shade,
    shaded: Option<((i32, i32), bool)>,
    display: Display,
    /// The corner on the screen and the size, in pixels.
    at: (i32, i32),
    size: (i32, i32),
    pane: Option<Pane>,
    reader: Option<Reader>,
    grab: Option<Grab>,
    /// Where it was before it was put next to others or into all the room there is.
    before: Option<Stand>,
    /// The same for the moment in which it is let go: where it was before it was dragged.
    taken: Option<Stand>,
    /// It gets its old size back while it is dragged out of its place.
    release: Option<Release>,
    /// Where it was before it got its half in Split View, and what was there before that.
    seat: Option<(Stand, Option<Stand>)>,
    /// Where it was before it filled the display, for as long as it does.
    out: Option<Stand>,
    flight: Option<Flight>,
    /// How far it is moved down to make way for the menu bar.
    drop: i32,
    popup: Option<Popup<Command>>,
    tiles: Option<Tiles>,
    /// What was chosen there. It is done once that menu is gone (scenes 96 and 97).
    then: Option<Choice>,
    look: Option<OpenLook>,
    ghost: Option<Ghost>,
    title: String,
    /// The press that has closed a menu does nothing else.
    deaf: bool,
    wants_look: bool,
    closing: bool,
    /// Hidden files are shown only because one of them was asked for.
    bared: bool,
    /// Only there for a test: the real mouse does not move it.
    unseen: bool,
}

struct Desk {
    text: Option<Text>,
    windows: Vec<Window>,
    drives: drives::Inventory,
    /// Start shell drag and drop after the frame, when no window is borrowed.
    outgoing: Option<(HWND, Arc<[PathBuf]>)>,
    pictures: Option<Pictures>,
    news: (Sender<News>, Receiver<News>),
    shared: Arc<Mutex<Shared>>,
    paper: Option<Backdrop>,
    paper_key: Option<PaperKey>,
    /// When the wallpaper was asked for; nothing while the answer is not there yet.
    looked: Option<Instant>,
    /// Only animations need a display thread. The resident Finder sleeps with no windows.
    beat: Option<beat::Beat>,
    /// Stopping the service and closing a window must not interrupt a file operation.
    working: usize,
    dark: bool,
    prefs: Prefs,
    writer: config::FinderWriter,
    favorites: Vec<PathBuf>,
    tags: Arc<ui::Tags>,
    layouts: Arc<ui::Layouts>,
    diary: Arc<Mutex<Diary>>,
    /// The tests want no window on the screen and leave no traces.
    unseen: bool,
    genie: Option<genie::Hand>,
    dock: Option<(Sender<super::worker::News>, isize)>,
    /// The same for every display it was told about.
    bars: Vec<((i32, i32), i32)>,
    /// When a window was expected last: what was made ready for it does not stay for ever.
    warm: Option<Instant>,
    /// Folders where somebody has been for a while, the last one first, and the one in front now with the time it came.
    recent: Vec<PathBuf>,
    stay: (PathBuf, Instant),
}

/// A folder counts as visited after this time: not one that the arrow keys only passed.
const VISIT: Duration = Duration::from_millis(1500);

/// How long the finder is ready for a window that does not come.
const WARM: Duration = Duration::from_secs(20);

fn prefs_file() -> PathBuf {
    config::folder().join("finder.txt")
}

impl Desk {
    fn new(shared: Arc<Mutex<Shared>>) -> Desk {
        let prefs = std::fs::read_to_string(prefs_file()).map_or_else(|_| Prefs::default(), |s| Prefs::parse(&s));
        Desk { text: None, windows: Vec::new(), drives: drives::Inventory::default(), outgoing: None, pictures: None, news: channel(), shared, paper: None, paper_key: None, looked: Some(Instant::now()), beat: None, working: 0, dark: system::dark(), prefs, writer: config::FinderWriter::default(), favorites: config::favorites(), tags: config::tags(), layouts: config::layouts(), diary: DIARY.clone(), unseen: false, genie: None, dock: None, bars: Vec::new(), warm: None, recent: Vec::new(), stay: (PathBuf::new(), Instant::now()) }
    }

    /// Runs until nobody can ask for anything any more or, with `once`, until the last window is closed.
    fn run(self, asked: &Receiver<Ask>, once: bool) {
        self.run_with(asked, once, None);
    }

    fn run_with(mut self, asked: &Receiver<Ask>, mut once: bool, mut control: Option<service::Control>) {
        self.writer.opened(&self.favorites, &self.tags, &self.layouts);
        frame::register();
        window::register();
        // The first question may have been asked before there was a queue to wake.
        let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)) };
        let mut last = Instant::now();
        let mut busy = false;
        loop {
            unsafe {
                if !busy {
                    // Without a window there is nothing to look after.
                    let rest = if self.windows.is_empty() && self.warm.is_none() { INFINITE } else { 1500 };
                    // A caret that stands still says when it is to fade.
                    let nap = self.windows.iter_mut().filter_map(|w| w.f.naps()).reduce(f32::min).map_or(rest, |s| rest.min((s * 1000.0).ceil() as u32));
                    let began = Instant::now();
                    MsgWaitForMultipleObjectsEx(None, nap, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                    self.windows.iter_mut().for_each(|w| w.f.slept(began.elapsed().as_secs_f32()));
                    last = Instant::now();
                }
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            if let Some(c) = control.as_mut() {
                let request = c.take();
                if request.stop {
                    // Stop taking new folders immediately. Existing windows keep their work and can close normally.
                    control = None;
                    once = true;
                } else if request.computer {
                    self.instead(Some(ui::COMPUTER.into()));
                }
            }
            loop {
                match asked.try_recv() {
                    Ok(a) => self.asked(a),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    // Orchard is going.
                    Err(_) => return,
                }
            }
            self.listen();
            // After a pause the first frame is an ordinary one, not a jump.
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            last = Instant::now();
            busy = self.frame(dt);
            if let Some((window, files)) = self.outgoing.take() {
                self = clip::while_carried(self, || clip::carry_out(window, &files));
                // Windows may have consumed the wake-up messages in its nested loop.
                busy = true;
                last = Instant::now();
            }
            if once && self.windows.is_empty() && self.working == 0 {
                return;
            }
            if busy {
                self.beat.get_or_insert_with(beat::Beat::new).wait();
                if let Some(rest) = Duration::from_millis(4).checked_sub(last.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        }
    }

    /// Takes in all that has come from the threads and the windows.
    fn listen(&mut self) {
        while let Ok(n) = self.news.1.try_recv() {
            self.heard(n);
        }
        for (w, what) in frame::take() {
            self.happened(w, what);
        }
        for (w, what) in clip::take_carried() {
            self.carried(w, what);
        }
        for e in window::take_events() {
            self.on_look(e);
        }
        self.look_after_paper();
    }

    fn text(&mut self) -> &mut Text {
        self.text.get_or_insert_with(|| {
            let (send, thread) = (self.news.0.clone(), unsafe { GetCurrentThreadId() });
            // Tens of megabytes: the window does not wait for them.
            aside(move || {
                let fonts = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
                for f in ["segoeui.ttf", "seguisym.ttf", "msyh.ttc", "YuGothM.ttc", "malgun.ttf"] {
                    if let Ok(data) = std::fs::read(fonts.join(f)) {
                        let _ = send.send(News::Font(data));
                    }
                }
                let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
            });
            Text::new()
        })
    }

    fn asked(&mut self, a: Ask) {
        match a {
            Ask::Open(folder) => self.open(folder.unwrap_or_else(reader::home), None),
            Ask::Show(file) => {
                // Programs are known by their path in small letters; the disk knows how it is really written.
                let file = std::fs::canonicalize(&file).map_or(file, |p| plain(&p));
                if let Some(p) = file.parent().map(Path::to_path_buf) {
                    self.open(p, Some(file));
                }
            }
            Ask::Warm => {
                self.text();
                self.warm = Some(Instant::now());
            }
            Ask::Instead(_, _, until) if Instant::now() > until => {}
            Ask::Instead(folder, answer, _) => {
                if let Some(i) = self.instead(folder) {
                    let _ = answer.send(self.windows[i].sheet.id());
                }
            }
            Ask::Choice(w, files) => {
                if let Some(i) = self.find(w) {
                    self.show_files(i, &files);
                }
            }
            Ask::Front(w) => {
                if self.find(w).is_some() && unsafe { GetForegroundWindow() }.0 as isize != w && !self.unseen {
                    to_front(HWND(w as *mut _));
                }
            }
            Ask::Run(c) => {
                let front = unsafe { GetForegroundWindow() }.0 as isize;
                let i = self.windows.iter().position(|w| w.sheet.id() == front).or(self.windows.len().checked_sub(1));
                match i {
                    Some(i) => {
                        self.windows[i].f.run(c);
                        self.act(i);
                    }
                    None => self.open(reader::home(), None),
                }
            }
            Ask::Choose(c) => {
                let front = unsafe { GetForegroundWindow() }.0 as isize;
                if let Some(i) = self.windows.iter().position(|w| w.sheet.id() == front) {
                    self.choose(i, c);
                }
            }
            Ask::Bar(display, bar) => {
                self.bars.retain(|b| b.0 != display);
                self.bars.push((display, bar));
            }
            Ask::Diary => self.tell_diary(),
        }
    }

    /// A window for a folder that was opened in the Explorer. Like the Explorer it takes the one that shows it already.
    fn instead(&mut self, folder: Option<PathBuf>) -> Option<usize> {
        let there = folder.as_ref().and_then(|p| self.windows.iter().enumerate().find_map(|(i, w)| Some((i, w.f.tab_with(p)?))));
        if let Some((i, tab)) = there {
            self.windows[i].f.select_tab(tab);
            self.act(i);
            let h = self.windows[i].sheet.hwnd;
            if !self.unseen {
                if unsafe { IsIconic(h) }.as_bool() {
                    let _ = unsafe { ShowWindow(h, SW_RESTORE) };
                }
                to_front(h);
            }
            return Some(i);
        }
        let before = self.windows.len();
        self.open(folder.unwrap_or_else(reader::home), None);
        (self.windows.len() > before).then_some(before)
    }

    /// Chooses files that somebody wanted to see, the hidden ones too.
    fn show_files(&mut self, i: usize, files: &[PathBuf]) {
        let w = &mut self.windows[i];
        if !w.f.prefs.order.hidden && files.iter().any(|f| reader::is_hidden(f)) {
            w.f.run(Command::Hidden);
            w.bared = true;
        }
        w.f.show_files(files);
        self.act(i);
    }

    fn open(&mut self, folder: PathBuf, file: Option<PathBuf>) {
        self.dark = system::dark();
        let display = Display::at_pointer();
        let send = self.news.0.clone();
        let thread = unsafe { GetCurrentThreadId() };
        let wake = move |send: &Sender<News>, n: News| {
            let heard = send.send(n).is_ok();
            let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
            heard
        };
        if self.pictures.is_none() {
            let send = send.clone();
            self.pictures = Some(Pictures::start(move |n| wake(&send, News::Picture(n))));
        }
        let Ok(sheet) = Sheet::window() else { return };
        let Ok(shadow) = Sheet::shadow(&sheet) else { return };
        let id = sheet.id();
        let mut f = Finder::new(&folder, self.prefs.clone());
        f.set_dark(self.dark);
        f.today = reader::today();
        f.dock = self.dock.is_some();
        f.set_recent(&self.recent);
        if self.windows.is_empty() { self.drives.refresh(); }
        if let Some(drives) = self.drives.snapshot() { f.set_drives(drives); }
        f.set_favorites(&self.favorites);
        f.set_tags(self.tags.clone());
        f.set_layouts(self.layouts.clone());
        // Not larger than the room there is, and each a little lower than the last.
        let (work, k) = (display.work, display.k);
        let most = ((work.right - work.left) as f32 / k - 20.0, (work.bottom - work.top) as f32 / k - 20.0);
        f.set_size(f.size().0.min(most.0), f.size().1.min(most.1));
        let size = ((f.size().0 * k).round() as i32, (f.size().1 * k).round() as i32);
        let step = (self.windows.len() % 6) as i32 * (24.0 * k) as i32;
        let at = (work.left + (work.right - work.left - size.0) / 2 + step, work.top + (work.bottom - work.top - size.1) / 3 + step);
        let reader = Reader::start(move |n| wake(&send, News::Read(id, n)));
        clip::accept(sheet.hwnd);
        let relaunch = if self.dock.is_none() && !self.unseen { taskbar::Relaunch::finder(sheet.hwnd) } else { None };
        self.windows.push(Window {
            fullscreen: None,
            _relaunch: relaunch,
            icon_request: 0,
            preview_request: 0,
            f,
            sheet,
            shadow,
            shade: Shade::new(k, true),
            shaded: None,
            display,
            at,
            size,
            pane: None,
            reader,
            grab: None,
            before: None,
            taken: None,
            release: None,
            seat: None,
            out: None,
            flight: None,
            drop: 0,
            popup: None,
            tiles: None,
            then: None,
            look: None,
            ghost: None,
            title: String::new(),
            deaf: false,
            wants_look: false,
            closing: false,
            bared: false,
            unseen: self.unseen,
        });
        self.look_after_paper();
        let i = self.windows.len() - 1;
        if let Some(file) = file {
            self.show_files(i, &[file]);
        }
        self.count_clipboard(i);
        self.tell_diary();
        self.act(i);
        // The window goes to its display before it is drawn: the scale is that of the display it is on.
        let _ = unsafe { SetWindowPos(self.windows[i].sheet.hwnd, None, at.0, at.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        // The first picture is there before the window is.
        self.draw(i);
        let h = self.windows[i].sheet.hwnd;
        if self.unseen {
            return;
        }
        unsafe {
            let _ = ShowWindow(h, SW_SHOW);
            to_front(h);
        }
    }

    // ---- what is heard

    fn heard(&mut self, n: News) {
        match n {
            News::Drive(drive) => self.drives.answered(drive),
            News::Read(w, tell) => {
                let Some(i) = self.find(w) else { return };
                let f = &mut self.windows[i].f;
                match tell {
                    reader::Tell::List(p, l) => f.listed(&p, l),
                    reader::Tell::Free(path, free) => if f.folder() == path { f.set_free(free); },
                    reader::Tell::Places(p) => f.set_places(p),
                    reader::Tell::Found(words, rows) => f.found(words, rows),
                }
                self.act(i);
            }
            News::Picture(pictures::Tell::Icon(w, serial, icon, b)) => {
                if let Some(i) = self.find(w).filter(|i| self.windows[*i].icon_request == serial) {
                    self.windows[i].f.picture(icon, b);
                }
            }
            News::Picture(pictures::Tell::Preview(w, serial, p)) => {
                if let Some(i) = self.find(w).filter(|i| self.windows[*i].preview_request == serial) {
                    self.windows[i].f.previewed(*p);
                    self.update_look(i);
                }
            }
            News::Problem(w, why) => self.problem(w, &why),
            News::Done(w, report, pasted) => {
                self.working -= 1;
                self.tell_diary();
                if let Some(why) = &report.trouble {
                    self.problem(w, why);
                }
                if pasted.is_some() && !report.made.is_empty() {
                    clip::clear(w);
                    self.windows.iter_mut().for_each(|w| w.f.set_cut(&[]));
                }
                if let Some(i) = self.find(w) {
                    self.windows[i].f.set_working(None);
                    self.windows[i].f.finished(report);
                    self.act(i);
                }
            }
            News::Picture(pictures::Tell::Programs(w, all, ending)) => {
                if let Some(i) = self.find(w) {
                    self.windows[i].f.set_programs(ending, all);
                }
            }
            News::Show(w, file) => {
                if let Some(i) = self.find(w) {
                    self.show_files(i, &[file]);
                }
            }
            News::Font(data) => {
                if let Some(text) = self.text.as_mut() {
                    text.add_fallback(data);
                    self.windows.iter_mut().for_each(|w| w.f.fonts_changed());
                }
            }
            News::Go(w, folder) => {
                if let Some(i) = self.find(w) {
                    self.windows[i].f.go(&folder);
                    self.act(i);
                }
            }
            News::Paper(new) => {
                self.looked = Some(Instant::now());
                // A wallpaper request can finish after the last window has closed.
                if self.windows.is_empty() { return; }
                let Some((key, b)) = new else { return };
                (self.paper, self.paper_key) = (Some(b), Some(key));
                self.windows.iter_mut().for_each(|w| {
                    w.pane = None;
                    w.f.moved();
                });
            }
        }
    }

    fn problem(&self, owner: isize, why: &str) {
        if self.unseen { return; }
        let text = HSTRING::from(why);
        let owner = self.find(owner).map(|_| owner);
        aside(move || {
            let _ = unsafe { MessageBoxW(owner.map(|w| HWND(w as *mut _)), &text, w!("Finder"), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND) };
        });
    }

    fn find(&self, w: isize) -> Option<usize> {
        self.windows.iter().position(|x| x.sheet.id() == w)
    }

    /// The glass of the sidebar shows the wallpaper: it is fetched for the first window and when it has changed. Even
    /// asking for its name takes Windows a while, so another thread does that too.
    fn look_after_paper(&mut self) {
        let Some(first) = self.windows.first() else { return };
        let old = self.paper_key.clone();
        if self.looked.is_none_or(|t| old.is_some() && t.elapsed() < Duration::from_secs(3)) {
            return;
        }
        self.looked = None;
        let now = reader::today();
        let (d, send, thread) = (first.display, self.news.0.clone(), unsafe { GetCurrentThreadId() });
        self.windows.iter_mut().for_each(|w| w.f.set_today(now));
        aside(move || {
            let (w, h) = (d.all.right - d.all.left, d.all.bottom - d.all.top);
            let (file, name) = system::wallpaper_at((d.all.left, d.all.top));
            let key = (name, w, h);
            let new = (old.as_ref() != Some(&key)).then(|| (key, system::wallpaper(file.as_ref(), w as u32, h as u32, d.k * BLUR / 11.0)));
            let _ = send.send(News::Paper(new));
            let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        });
    }

    /// Tells all windows what can be taken back now.
    fn tell_diary(&mut self) {
        let Ok(mut d) = self.diary.lock() else { return };
        let undo = d.done.last().map(|c| c.0.clone());
        let redo = d.undone.last().map(|c| c.0.clone());
        let moved = std::mem::take(&mut d.moved);
        drop(d);
        self.windows.iter_mut().for_each(|w| (w.f.undo, w.f.redo) = (undo.clone(), redo.clone()));
        for change in moved {
            self.follow_names(&change);
        }
    }

    fn follow_names(&mut self, change: &jobs::Change) {
        match change {
            jobs::Change::Several(all) => all.iter().for_each(|item| self.follow_names(item)),
            jobs::Change::Moved(paths) => {
                let (tags, favorites) = ui::Tags::follow(&mut self.tags, &mut self.favorites, paths);
                if tags {
                    self.share_tags();
                }
                if ui::Layouts::follow(&mut self.layouts, paths) {
                    self.share_layouts();
                }
                if favorites {
                    let mut seen = std::collections::HashSet::new();
                    self.favorites.retain(|p| seen.insert(p.as_os_str().to_ascii_lowercase()));
                    self.share_favorites();
                }
            }
            _ => {}
        }
    }

    fn count_clipboard(&mut self, i: usize) {
        let (files, moving) = clip::files(self.windows[i].sheet.id());
        for w in &mut self.windows {
            w.f.clip = files.len();
            w.f.set_cut(if moving { &files } else { &[] });
        }
    }

    // ---- what happens on a window

    fn happened(&mut self, id: isize, what: Happening) {
        let Some(i) = self.find(id) else { return };
        let k = self.windows[i].display.k;
        let point = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        let mouse = |x: i32, y: i32, clicks: u8, mods| Mouse { x: x as f32 / k, y: y as f32 / k, clicks, mods };
        let w = &mut self.windows[i];
        match what {
            Happening::Move(x, y) => {
                let (x, y) = point(x, y);
                if w.grab.is_none() && w.popup.is_none() {
                    w.f.pointer_moved(x, y);
                    frame::set_pointer(w.shape(x, y));
                }
            }
            Happening::Down(x, y, clicks, mods) => {
                if w.popup.is_some() {
                    w.deaf = true;
                    return;
                }
                w.deaf = false;
                let m = mouse(x, y, clicks, mods);
                match w.f.grip(m.x, m.y).filter(|_| w.is_loose()) {
                    Some(grip) => w.grab = Some(Grab { from: pointer(), at: w.at, size: w.size, grip: Some(grip) }),
                    None => {
                        w.f.press(m);
                        if let Some(g) = self.genie.as_ref().filter(|_| w.f.holds_minimize()) {
                            g.send(genie::Ask::Ready(w.sheet.hwnd.0 as isize, false));
                        }
                    }
                }
            }
            Happening::Up(x, y, mods) => {
                if w.deaf {
                    w.deaf = false;
                    return;
                }
                if w.grab.take().is_none() {
                    w.f.release(mouse(x, y, 1, mods));
                }
                w.ghost = None;
            }
            Happening::Lost => {
                w.grab = None;
                w.f.lost();
            }
            Happening::Context(x, y, mods) => {
                if w.popup.is_none() {
                    w.f.context(mouse(x, y, 1, mods));
                }
            }
            Happening::Middle(x, y, mods) => {
                if w.popup.is_none() {
                    w.f.middle(mouse(x, y, 1, mods));
                }
            }
            Happening::Side(forward) => {
                if w.popup.is_none() {
                    w.f.run(if forward { Command::Forward } else { Command::Back });
                }
            }
            Happening::Wheel(x, y, dx, dy) => {
                if w.popup.is_none() {
                    let (x, y) = point(x, y);
                    w.f.wheel(x, y, dx, dy);
                }
            }
            Happening::Leave => w.f.left_window(),
            Happening::Key(key, mods) => return self.typed(i, key, mods),
            // It walks on through files and letters. What it does to files it does once: Windows sends it dozens of times.
            Happening::Held(key, mods) => {
                let walks = matches!(key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Tab);
                if walks || w.f.is_typing() && matches!(key, Key::Backspace | Key::Delete) {
                    return self.typed(i, key, mods);
                }
            }
            // The space bar held for too long would open and close Quick Look all the time.
            Happening::Again(' ') if !w.f.is_typing() => {}
            Happening::Letter(c) | Happening::Again(c) => {
                if w.popup.is_none() {
                    w.f.letter(c);
                }
            }
            Happening::Focus(on) => {
                // Quick Look and the menus do not take the keyboard, so this is always another window.
                w.f.set_active(on);
                w.shaded = None;
                if !on && let Some(p) = &mut w.popup {
                    p.close(false);
                }
                if !on && let Some(t) = &mut w.tiles {
                    t.close();
                }
                if on {
                    self.count_clipboard(i);
                }
            }
            Happening::Moved => {
                let mut r = RECT::default();
                if unsafe { !IsIconic(w.sheet.hwnd).as_bool() && GetWindowRect(w.sheet.hwnd, &mut r).is_ok() } {
                    // Something else has moved it, for example a program that arranges windows.
                    if w.flight.is_none() && (r.left, r.top) != w.corner() {
                        w.at = (r.left, r.top - w.drop);
                        w.f.moved();
                    }
                }
            }
            Happening::Drives => self.drives.device_changed(),
            Happening::Look => {
                self.beat = None;
                self.dark = system::dark();
                self.paper_key = None;
                let dark = self.dark;
                for w in &mut self.windows {
                    w.f.set_dark(dark);
                    w.pane = None;
                    if let Some(r) = &w.reader {
                        r.ask(reader::Ask::Places);
                    }
                }
            }
            Happening::Clipboard => self.count_clipboard(i),
            Happening::Place(tile) if w.out.is_none() => {
                (w.grab, w.release) = (None, None);
                w.before = w.before.or(w.taken.take());
                w.put_on(tile, Display::at_pointer());
            }
            Happening::Place(_) => {}
            Happening::Seat(to) => w.sit(to),
            Happening::Close => w.closing = true,
        }
        self.act(i);
    }

    fn typed(&mut self, i: usize, key: Key, mods: Mods) {
        if let Some(t) = self.windows[i].tiles.as_mut().filter(|t| key == Key::Escape && !t.gone()) {
            t.close();
        } else if self.windows[i].popup.is_some() {
            self.text();
            let (Some(text), Some(p)) = (self.text.as_mut(), self.windows[i].popup.as_mut()) else { return };
            if let Some(c) = p.key(key, text) {
                self.windows[i].f.run(c);
            }
        } else {
            self.windows[i].f.key(key, mods);
        }
        self.act(i);
    }

    fn carried(&mut self, id: isize, what: Carried) {
        let Some(i) = self.find(id) else { return };
        let w = &mut self.windows[i];
        let (at, k) = (w.corner(), w.display.k);
        let place = |x: i32, y: i32| ((x - at.0) as f32 / k, (y - at.1) as f32 / k);
        match what {
            Carried::Over { files, x, y, copy } => {
                let (x, y) = place(x, y);
                w.f.carried_group(files, x, y, copy);
            }
            Carried::Away => w.f.carried_away(),
            Carried::Dropped { files, x, y, action } => {
                let (x, y) = place(x, y);
                let copy = action == Delivery::Copy;
                w.f.carried_group(files, x, y, copy);
                let trash = w.f.takes() == Some(Path::new(ui::TRASH));
                if action == Delivery::Trash && trash || matches!(action, Delivery::Copy | Delivery::Move) && !trash {
                    w.f.put_down(ui::Mods { ctrl: copy, shift: action == Delivery::Move, alt: false });
                } else {
                    w.f.carried_away();
                }
            }
        }
        let offer = w.f.moves_here().map(|moving| {
            if w.f.takes() == Some(Path::new(ui::TRASH)) { Delivery::Trash } else { Delivery::transfer(moving) }
        });
        clip::set_delivery(id, offer);
        self.act(i);
    }

    /// Does what the finder has written down.
    fn act(&mut self, i: usize) {
        loop {
            let acts = self.windows[i].f.take_acts();
            if acts.is_empty() {
                break;
            }
            for a in acts {
                self.does(i, a);
            }
        }
    }

    fn does(&mut self, i: usize, a: Act) {
        let w = &mut self.windows[i];
        let id = w.sheet.id();
        let ask = |a: reader::Ask| if let Some(r) = &w.reader { r.ask(a) };
        match a {
            Act::Watch(all) => {
                let here = all.iter().find(|p| **p == w.f.folder()).cloned();
                ask(reader::Ask::Watch(all, here));
            }
            Act::RefreshDrives => self.drives.refresh(),
            Act::Order(o) => ask(reader::Ask::Order(o)),
            Act::Search(s) => ask(reader::Ask::Search(s)),
            Act::Icons(all) => {
                if let Some(reader) = &self.pictures {
                    w.icon_request = reader.ask(pictures::Ask::Icons(id, all));
                }
            }
            Act::Preview(p) => {
                if let Some(reader) = &self.pictures {
                    w.preview_request = reader.ask(pictures::Ask::Preview(id, p));
                }
            }
            Act::Open(all) => {
                let (send, thread) = (self.news.0.clone(), unsafe { GetCurrentThreadId() });
                aside(move || {
                    for f in &all {
                        let Some(folder) = clip::folder_behind(f) else {
                            clip::open(id, f);
                            continue;
                        };
                        let _ = send.send(News::Go(id, folder));
                        let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
                    }
                });
            }
            Act::OpenWith(f) => aside(move || clip::open_with(id, &f)),
            Act::Programs(ending) => {
                if let Some(reader) = &self.pictures {
                    reader.ask(pictures::Ask::Programs(id, ending));
                }
            }
            Act::OpenIn(files, program) => aside(move || {
                pictures::open_in(&files, &program);
                // Some programs fetch the files only once they have started.
                pump(Duration::from_secs(5));
            }),
            Act::GoTo(text) => {
                let (send, thread, here) = (self.news.0.clone(), unsafe { GetCurrentThreadId() }, w.f.folder().to_path_buf());
                // A disk that sleeps or is on the network takes its time to answer.
                aside(move || {
                    let news = match reader::place_of(&text, &here) {
                        Some(reader::Way::Folder(p)) => News::Go(id, p),
                        Some(reader::Way::File(p)) => News::Show(id, p),
                        Some(reader::Way::Elsewhere(p)) => return actions::open(p),
                        None => News::Problem(id, format!("{} «{text}».", t("Нет такой папки:", "There is no folder"))),
                    };
                    let _ = send.send(news);
                    let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
                });
            }
            Act::Original(shortcut) => {
                let (send, thread) = (self.news.0.clone(), unsafe { GetCurrentThreadId() });
                aside(move || {
                    let news = match clip::original(&shortcut).filter(|p| p.exists()) {
                        Some(path) if path.to_string_lossy().starts_with("\\\\") => return actions::show_in_folder(&path.to_string_lossy()),
                        Some(path) if path.parent().is_none() => News::Go(id, path),
                        Some(path) => News::Show(id, path),
                        None => News::Problem(id, t("Не удалось найти оригинал ярлыка.", "Could not locate the original item.").into()),
                    };
                    let _ = send.send(news);
                    let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
                });
            }
            Act::Favorite(path, keep) => self.favorite(path, keep),
            Act::Arrange(layouts) => {
                self.layouts = layouts;
                self.share_layouts();
            }
            Act::Mark(files, tag) => {
                if Arc::make_mut(&mut self.tags).toggle(&files, tag) {
                    self.share_tags();
                }
            }
            Act::Keep(path) => {
                if let Some((post, dock)) = self.dock.clone() {
                    aside(move || {
                        let program = super::apps::program_in(&path);
                        super::worker::send_news(&post, dock, super::worker::News::Keep(path, program));
                    });
                }
            }
            Act::Explore(all) => match all.as_slice() {
                [one] if one.is_dir() => {
                    instead::spare(one);
                    actions::open(one.to_string_lossy().into_owned());
                }
                [first, ..] => {
                    first.parent().into_iter().for_each(instead::spare);
                    actions::show_in_folder(&first.to_string_lossy());
                }
                [] => {}
            },
            Act::Info(all) => aside(move || {
                clip::show_info(&all);
                // Windows shows it on this thread or on one that needs it to stay for a moment.
                pump(Duration::from_secs(3));
            }),
            Act::Trash => actions::open("shell:RecycleBinFolder"),
            Act::Do(job) => self.work(id, job, None),
            Act::Copy(files, moving) => drop(clip::copy_files(id, &files, moving)),
            Act::CopyText(s) => drop(clip::copy_text(id, &s)),
            Act::Paste { into, moving } => {
                let (files, cut) = clip::files(id);
                if !files.is_empty() {
                    let (job, gone) = if moving || cut { (Job::Move { files: files.clone(), into }, Some(files)) } else { (Job::Copy { files, into }, None) };
                    self.work(id, job, gone.filter(|_| cut));
                }
            }
            Act::PasteText => {
                if let Some(s) = clip::text(id) {
                    w.f.paste_text(s.lines().next().unwrap_or(""));
                }
            }
            Act::Menu(items, x, y) => {
                let (d, at) = (w.display, w.corner());
                let at = ((at.0 - d.all.left) as f32 / d.k + x, (at.1 - d.all.top) as f32 / d.k + y);
                let dark = self.dark;
                self.text();
                if let Some(text) = self.text.as_mut() {
                    self.windows[i].popup = Popup::open(items, at, (d.all.left, d.all.top), d.size(), d.k, dark, text);
                }
            }
            Act::NewWindow(p) => self.open(p, None),
            Act::Carry(_) => {
                let k = w.display.k;
                self.text();
                let canvas = self.text.as_mut().and_then(|t| self.windows[i].f.ghost(t, k));
                self.windows[i].ghost = canvas.and_then(|canvas| {
                    let layer = Layer::new(w!("")).ok()?;
                    layer.let_clicks_through();
                    Some(Ghost { layer, canvas })
                });
            }
            Act::Look(on) => {
                w.wants_look = on;
                if !on {
                    self.close_look(i);
                } else {
                    self.update_look(i);
                }
            }
            Act::Grab if !w.is_loose() => {}
            Act::Grab => {
                w.grab = Some(Grab { from: pointer(), at: w.at, size: w.size, grip: None });
                w.taken = Some((w.at, w.size));
                if !w.unseen {
                    snap::carry(w.sheet.id());
                }
            }
            Act::Close => w.closing = true,
            Act::Minimize => {
                let id = w.sheet.hwnd.0 as isize;
                if !self.genie.as_ref().is_some_and(|g| g.send(genie::Ask::Minimize(vec![id]))) {
                    let _ = unsafe { ShowWindow(w.sheet.hwnd, SW_MINIMIZE) };
                }
            }
            // One of the two in Split View goes back from there first.
            Act::Zoom | Act::Full if split::leave(w.sheet.id()) => {}
            Act::Zoom => w.zoom(),
            Act::Put(tile) => w.put(tile),
            Act::PutBack => w.put_back(),
            Act::Full => match &mut w.tiles {
                Some(t) => {
                    t.close();
                    w.then = Some(Choice::Full);
                }
                None => w.toggle_full(),
            },
            Act::Tiles(button) => {
                if w.popup.is_none() && w.tiles.is_none() && w.is_loose() && !w.unseen && w.seat.is_none() {
                    let (d, at) = (w.display, w.corner());
                    let button = button.shift((at.0 - d.all.left) as f32 / d.k, (at.1 - d.all.top) as f32 / d.k);
                    w.tiles = Tiles::open(button, (d.all.left, d.all.top), d.size(), d.k, self.dark);
                }
            }
        }
    }

    fn choose(&mut self, i: usize, c: Choice) {
        match c {
            Choice::Tile(tile) => self.windows[i].put(tile),
            Choice::Full => self.windows[i].toggle_full(),
            Choice::Group(g) => self.arrange(i, g),
            Choice::Split(side) => {
                split::begin(self.windows[i].sheet.id(), side);
            }
        }
    }

    /// Puts windows of the finder next to each other, this one first and then those that lie highest. Windows of other
    /// programs stay where they are.
    fn arrange(&mut self, i: usize, g: Group) {
        let (front, display) = (self.windows[i].sheet.hwnd, self.windows[i].display);
        let mut order = vec![i];
        let mut next = unsafe { GetTopWindow(None) };
        while let Ok(h) = next.as_ref().copied() {
            let own = self.windows.iter().position(|w| w.sheet.hwnd == h && h != front && w.display == display && w.is_loose());
            order.extend(own.filter(|_| unsafe { !IsIconic(h).as_bool() }));
            next = unsafe { GetWindow(h, GW_HWNDNEXT) };
        }
        let mut above = front;
        for (i, tile) in order.into_iter().zip(g.tiles()) {
            let w = &mut self.windows[i];
            w.put(*tile);
            if w.sheet.hwnd != front {
                let _ = unsafe { SetWindowPos(w.sheet.hwnd, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                above = w.sheet.hwnd;
            }
        }
    }

    /// Work on files has a thread of its own, on which Windows can ask its questions.
    fn work(&mut self, w: isize, job: Job, pasted: Option<Vec<PathBuf>>) {
        // Windows shows nothing while it is at this.
        let word = match job {
            Job::Pack(_) => Some(t("Сжатие…", "Compressing…")),
            Job::Unpack(_) => Some(t("Распаковка…", "Expanding…")),
            _ => None,
        };
        if let Some((i, word)) = self.find(w).zip(word) {
            self.windows[i].f.set_working(Some(word.into()));
        }
        let (send, thread) = (self.news.0.clone(), unsafe { GetCurrentThreadId() });
        let diary = self.diary.clone();
        let silent = self.unseen;
        self.working += 1;
        aside(move || {
            let report = jobs::run(job, jobs::Desk { owner: w, silent }, &diary);
            let _ = send.send(News::Done(w, report, pasted));
            let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        });
    }

    // ---- Quick Look

    /// Where a file is shown now, in points of its display.
    fn icon_place(w: &Window) -> Rect {
        let r = w.f.lead_rect().unwrap_or(Rect::new(w.f.size().0 * 0.5, w.f.size().1 * 0.5, 20.0, 20.0));
        let at = w.corner();
        r.shift((at.0 - w.display.all.left) as f32 / w.display.k, (at.1 - w.display.all.top) as f32 / w.display.k)
    }

    /// Shows the file that is chosen, once its preview is there. Until then what was shown before stays.
    fn update_look(&mut self, i: usize) {
        let w = &self.windows[i];
        let one = w.f.chosen();
        let (Some(p), Some(e)) = (w.f.preview().cloned(), one.first()) else { return };
        if !w.wants_look || p.path != e.path || w.look.as_ref().is_some_and(|l| l.path == p.path && !l.look.is_closing()) {
            return;
        }
        let facts = if e.folder { e.kind.to_string() } else { format!("{} — {}", e.kind, ui::entry::size_text(e.size)) };
        let (name, path, d, from) = (e.label.clone(), p.path.clone(), w.display, Desk::icon_place(w));
        if let Some(l) = self.windows[i].look.as_mut().filter(|l| !l.look.is_closing()) {
            l.look.set(p, name, facts);
            l.path = path;
            return;
        }
        let dark = self.dark;
        let mut look = Look::new(p, name, facts, from, d.size(), self.text());
        look.dark = dark;
        let (win, k) = (look.window(), d.k);
        let (pw, ph) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let shot = window::capture((win.x * k).round() as i32 + d.all.left, (win.y * k).round() as i32 + d.all.top, pw, ph);
        let pane = look.pane(&Backdrop::new(pw as usize, ph as usize, &shot, 14.0 * k));
        if let Ok(layer) = Layer::new(w!("Orchard Quick Look")) {
            self.windows[i].look = Some(OpenLook { look, layer, pane, canvas: Canvas::new(pw, ph), path, display: d, grab: None });
        }
    }

    fn close_look(&mut self, i: usize) {
        let w = &mut self.windows[i];
        let to = Desk::icon_place(w);
        if let Some(l) = &mut w.look {
            l.look.close(to);
            l.layer.let_clicks_through();
        }
        w.wants_look = false;
    }

    /// The mouse on Quick Look.
    fn on_look(&mut self, e: window::Event) {
        let window::Event::Mouse(id, input, x, y) = e else { return };
        let Some(i) = self.windows.iter().position(|w| w.look.as_ref().is_some_and(|l| l.layer.id() == id)) else { return };
        self.text();
        let (Some(text), Some(l)) = (self.text.as_mut(), self.windows[i].look.as_mut()) else { return };
        let k = l.display.k;
        let (px, py) = ((x - l.display.all.left) as f32 / k, (y - l.display.all.top) as f32 / k);
        match input {
            window::Input::Move => {
                l.look.point(px, py, text);
                if let Some((from, r)) = l.grab {
                    l.look.rect = r.shift((x - from.x) as f32 / k, (y - from.y) as f32 / k);
                }
            }
            window::Input::LeftDown if l.look.hit(px, py, text) == Some(LookAct::Grab) => {
                unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(l.layer.hwnd) };
                l.grab = Some((POINT { x, y }, l.look.rect));
            }
            window::Input::LeftUp => {
                let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
                if l.grab.take().is_some() {
                    return;
                }
                match l.look.hit(px, py, text) {
                    Some(LookAct::Close) => {
                        self.windows[i].f.look_closed();
                        self.close_look(i);
                    }
                    Some(LookAct::Open) => {
                        let (path, id) = (l.path.clone(), self.windows[i].sheet.id());
                        aside(move || clip::open(id, &path));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // ---- every frame

    fn frame(&mut self, dt: f32) -> bool {
        self.close_windows();
        let mut busy = false;
        if !self.windows.is_empty() {
            self.text();
            let visible = self.windows.iter().any(|w| w.f.on_computer() && !unsafe { IsIconic(w.sheet.hwnd) }.as_bool());
            let (send, thread) = (self.news.0.clone(), unsafe { GetCurrentThreadId() });
            let snapshot = self.drives.poll(visible, move |drive| {
                if send.send(News::Drive(drive)).is_ok() {
                    let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
                }
            });
            if let Some(drives) = snapshot {
                self.windows.iter_mut().for_each(|w| w.f.set_drives(drives.clone()));
            }
        }
        for i in 0..self.windows.len() {
            let all = self.windows[i].display.all;
            self.windows[i].make_way(self.bars.iter().find(|b| b.0 == (all.left, all.top)).map_or(0, |b| b.1));
            busy |= self.windows[i].follow_grab(dt) | self.windows[i].fly(dt);
            self.carry_on(i);
            // What is minimized is not drawn, so it always has something new to show: that has time until it is back.
            let away = unsafe { IsIconic(self.windows[i].sheet.hwnd) }.as_bool();
            if self.windows[i].f.step(dt) {
                busy |= !away;
                self.act(i);
            }
            self.draw(i);
            // Drawing may have found icons that are missing.
            self.act(i);
            busy |= self.step_popup(i, dt) | self.step_tiles(i, dt) | self.step_look(i, dt);
        }
        self.look_where();
        self.publish();
        busy
    }

    /// Keeps the folders that were visited last, for all windows together. They are forgotten with Orchard.
    fn look_where(&mut self) {
        let Some(here) = self.windows.iter().find(|w| w.f.is_active()).map(|w| w.f.folder()) else { return };
        if here.as_os_str() == ui::COMPUTER { return; }
        if here != self.stay.0 {
            self.stay = (here.to_path_buf(), Instant::now());
        } else if self.stay.1.elapsed() > VISIT && self.recent.first() != Some(&self.stay.0) {
            self.recent.retain(|p| *p != self.stay.0);
            self.recent.insert(0, self.stay.0.clone());
            self.recent.truncate(11);
            self.windows.iter_mut().for_each(|w| w.f.set_recent(&self.recent));
        }
    }

    /// One list for every open window. No filesystem access on this thread, even for
    /// a favorite on a drive which has been disconnected since it was added.
    fn favorite(&mut self, path: PathBuf, keep: bool) {
        if !path.is_absolute() || path.file_name().is_none() {
            return;
        }
        let current = self.favorites.iter().position(|p| p.as_os_str().eq_ignore_ascii_case(path.as_os_str()));
        match (current, keep) {
            (None, true) => self.favorites.push(path),
            (Some(i), false) => { self.favorites.remove(i); }
            _ => return,
        }
        self.share_favorites();
    }

    fn share_layouts(&mut self) {
        for w in &mut self.windows {
            w.f.set_layouts(self.layouts.clone());
        }
        if !self.unseen {
            self.writer.layouts(&self.layouts);
        }
    }

    fn share_tags(&mut self) {
        for w in &mut self.windows {
            w.f.set_tags(self.tags.clone());
        }
        if !self.unseen {
            self.writer.tags(&self.tags);
        }
    }

    fn share_favorites(&mut self) {
        for w in &mut self.windows {
            w.f.set_favorites(&self.favorites);
        }
        if !self.unseen {
            self.writer.favorites(&self.favorites);
        }
    }

    fn close_windows(&mut self) {
        for i in (0..self.windows.len()).filter(|i| self.windows[*i].closing).collect::<Vec<_>>().into_iter().rev() {
            let w = self.windows.remove(i);
            if let Some(p) = &self.pictures {
                p.forget(w.sheet.id());
            }
            clip::refuse(w.sheet.hwnd);
            let hidden = if w.bared { self.prefs.order.hidden } else { w.f.prefs.order.hidden };
            self.prefs = w.f.prefs.clone();
            self.prefs.order.hidden = hidden;
            full::leave_own(w.sheet.id());
            if let Some((_, (pw, ph))) = w.before.or(w.out).or(w.flight.as_ref().map(|f| stand_of(f.goal()))) {
                self.prefs.size = (pw as f32 / w.display.k, ph as f32 / w.display.k);
            }
            if !self.unseen {
                self.writer.write(self.prefs.text());
            }
            if self.windows.is_empty() {
                // Nothing is kept for a finder nobody looks at.
                (self.text, self.pictures, self.paper, self.paper_key) = (None, None, None, None);
                self.beat = None;
                self.warm = None;
            }
        }
        if self.warm.is_some_and(|t| t.elapsed() > WARM) {
            self.warm = None;
            if self.windows.is_empty() {
                self.text = None;
            }
        }
    }

    /// Tells the menu bar what its menus have to look like.
    fn publish(&self) {
        let front = self.windows.iter().find(|w| w.f.is_active());
        if let Ok(s) = self.shared.lock() {
            match (front, &s.front) {
                (Some(w), Some((id, f))) if *id == w.sheet.id() && w.f.matches_menu(f) => return,
                (None, None) => return,
                _ => {}
            }
        }
        let next = front.map(|w| (w.sheet.id(), Arc::new(w.f.facts())));
        if let Ok(mut s) = self.shared.lock() {
            s.front = next;
        }
    }

    /// What is carried follows the pointer; outside of the window Windows takes it over, for other programs.
    fn carry_on(&mut self, i: usize) {
        let w = &mut self.windows[i];
        if w.f.carrying().is_none() {
            w.ghost = None;
            return;
        }
        let p = pointer();
        if let Some(g) = &mut w.ghost {
            let k = w.display.k;
            g.layer.show(&g.canvas, p.x - (38.0 * k) as i32, p.y - (30.0 * k) as i32);
        }
        let at = w.corner();
        let inside = (at.0..at.0 + w.size.0).contains(&p.x) && (at.1..at.1 + w.size.1).contains(&p.y);
        if !inside {
            let Some(files) = w.f.outgoing_files() else { return };
            let h = w.sheet.hwnd;
            w.f.carried_away();
            w.ghost = None;
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            }
            self.outgoing = Some((h, files));
        }
    }

    /// Says what would happen with what is over a window now, and shows it.
    fn answer_carried(&mut self, dt: f32) {
        for (w, what) in clip::take_carried() {
            self.carried(w, what);
        }
        for i in 0..self.windows.len() {
            if self.windows[i].f.step(dt) {
                self.act(i);
            }
            self.draw(i);
        }
    }

    fn draw(&mut self, i: usize) {
        let Some(text) = self.text.as_mut() else {
            self.text();
            return self.draw(i);
        };
        let w = &mut self.windows[i];
        if unsafe { IsIconic(w.sheet.hwnd).as_bool() } {
            return;
        }
        w.follow_display();
        let (d, k) = (w.display, w.display.k);
        let pane = w.pane.get_or_insert_with(|| {
            let flat = Backdrop::flat([110, 90, 80]);
            Pane::new(ui::glass(self.dark), self.paper.as_ref().unwrap_or(&flat)).placed(d.all.left as f32, d.all.top as f32)
        });
        let loose = w.grab.as_ref().is_some_and(|g| g.grip.is_some()) || w.flight.is_some();
        let new_size = w.sheet.size() != w.size || w.sheet.is_loose() && !loose;
        if !w.sheet.resize(w.size.0, w.size.1, loose) {
            return;
        }
        let part = w.f.paint(&mut w.sheet.pixels(), text, pane, (w.at.0 as f32, w.at.1 as f32), k);
        if part.is_some() || new_size {
            w.sheet.show(Some(w.corner()), part.filter(|_| !new_size));
        }
        let title = w.f.title();
        if title != w.title {
            let _ = unsafe { SetWindowTextW(w.sheet.hwnd, &HSTRING::from(&title)) };
            w.title = title;
        }
        w.draw_shadow(loose);
    }

    fn step_popup(&mut self, i: usize, dt: f32) -> bool {
        let w = &mut self.windows[i];
        let (Some(p), Some(text)) = (&mut w.popup, self.text.as_mut()) else { return false };
        let (at, d) = (pointer(), w.display);
        let chosen = p.step(((at.x - d.all.left) as f32 / d.k, (at.y - d.all.top) as f32 / d.k), dt, text);
        if p.gone() {
            w.popup = None;
        }
        if let Some(c) = chosen {
            w.f.run(c);
            self.act(i);
        }
        true
    }

    fn step_tiles(&mut self, i: usize, dt: f32) -> bool {
        let w = &mut self.windows[i];
        let (Some(m), Some(text)) = (&mut w.tiles, self.text.as_mut()) else { return false };
        let (at, d) = (pointer(), w.display);
        let chosen = m.step(((at.x - d.all.left) as f32 / d.k, (at.y - d.all.top) as f32 / d.k), dt, text);
        w.then = chosen.or(w.then);
        if m.gone() {
            w.tiles = None;
            if let Some(c) = w.then.take() {
                self.choose(i, c);
            }
        }
        true
    }

    fn step_look(&mut self, i: usize, dt: f32) -> bool {
        // Nothing chosen any more: nothing to look at.
        if self.windows[i].wants_look && self.windows[i].f.chosen().is_empty() && self.windows[i].look.is_some() {
            self.windows[i].f.look_closed();
            self.close_look(i);
        }
        let w = &mut self.windows[i];
        let (Some(l), Some(text)) = (&mut w.look, self.text.as_mut()) else { return false };
        let k = l.display.k;
        let moved = l.look.step(dt);
        if moved {
            l.look.paint(&mut l.canvas, text, &l.pane, k);
        }
        if moved || l.grab.is_some() {
            let win = l.look.window();
            l.layer.show(&l.canvas, (win.x * k).round() as i32 + l.display.all.left, (win.y * k).round() as i32 + l.display.all.top);
        }
        let busy = moved || l.grab.is_some();
        if l.look.gone() {
            w.look = None;
        }
        busy
    }
}

impl Window {
    fn shape(&self, x: f32, y: f32) -> windows::core::PCWSTR {
        match self.f.grip(x, y).filter(|_| self.is_loose()) {
            Some(Grip { x: 0, .. }) => IDC_SIZENS,
            Some(Grip { y: 0, .. }) => IDC_SIZEWE,
            Some(g) if g.x == g.y => IDC_SIZENWSE,
            Some(_) => IDC_SIZENESW,
            None => match self.f.cursor(x, y) {
                Cursor::Arrow => IDC_ARROW,
                Cursor::Text => IDC_IBEAM,
                Cursor::Divider => IDC_SIZEWE,
            },
        }
    }

    /// Moves the window or its edge after the pointer. Returns whether it is held.
    fn follow_grab(&mut self, dt: f32) -> bool {
        let Some(g) = &self.grab else {
            // It was let go before it had its old size: it gets that where it is.
            if let Some(r) = self.release.take() {
                let p = pointer();
                self.send(stand_of(r.end((p.x as f32, p.y as f32))), Way::Tile);
            }
            return false;
        };
        if self.unseen {
            return true;
        }
        if unsafe { GetAsyncKeyState(super::physical(VK_LBUTTON).0 as i32) } >= 0 {
            self.grab = None;
            return true;
        }
        let p = pointer();
        // Its title never gets under the menu bar.
        let top = Display::at_pointer().work.top;
        let (dx, dy) = (p.x - g.from.x, p.y - g.from.y);
        match g.grip {
            None => {
                if let Some(r) = &mut self.release {
                    let going = r.step(dt);
                    let ((x, y), size) = stand_of(r.rect((p.x as f32, p.y as f32)));
                    let at = (x, y.max(top));
                    if !going {
                        (self.release, self.grab) = (None, Some(Grab { from: p, at, size, grip: None }));
                    }
                    self.place(at, size);
                    return true;
                }
                let at = (g.at.0 + dx, (g.at.1 + dy).max(top));
                if at != self.at {
                    // A window that has a place gets its size back as soon as it is moved.
                    if let Some(home) = self.before.take() {
                        self.f.placed = false;
                        self.taken = Some(home);
                        self.release = Some(Release::new(rect_of((g.at, g.size)), (home.1.0 as f32, home.1.1 as f32), (g.from.x as f32, g.from.y as f32)));
                        return true;
                    }
                    self.at = at;
                    unsafe {
                        let _ = SetWindowPos(self.sheet.hwnd, None, at.0, at.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                    self.f.moved();
                }
            }
            Some(grip) => {
                let k = self.display.k;
                let least = ((LEAST.0 * k).round() as i32, (LEAST.1 * k).round() as i32);
                let size = ((g.size.0 + dx * grip.x as i32).max(least.0), (g.size.1 + dy * grip.y as i32).max(least.1));
                let at = (if grip.x < 0 { g.at.0 + g.size.0 - size.0 } else { g.at.0 }, if grip.y < 0 { g.at.1 + g.size.1 - size.1 } else { g.at.1 });
                if (at, size) != (self.at, self.size) {
                    (self.before, self.f.placed) = (None, false);
                    self.place(at, size);
                }
            }
        }
        true
    }

    /// Gives it a place and a size, both of which are shown with the next picture.
    fn place(&mut self, at: (i32, i32), size: (i32, i32)) {
        // The glass is only made anew where it has to be: with the right edge alone the sidebar stays as it is.
        if at != self.at || size == self.size {
            self.f.moved();
        }
        (self.at, self.size) = (at, size);
        self.f.set_size(size.0 as f32 / self.display.k, size.1 as f32 / self.display.k);
    }

    /// Whether it can be moved and pulled now.
    fn is_loose(&self) -> bool {
        self.out.is_none() && self.flight.is_none()
    }

    /// Where its corner is on the desktop.
    fn corner(&self) -> (i32, i32) {
        (self.at.0, self.at.1 + self.drop)
    }

    /// Where it is, or will be in a moment.
    fn goal(&self) -> Stand {
        self.flight.as_ref().map_or((self.at, self.size), |f| stand_of(f.goal()))
    }

    fn send(&mut self, to: Stand, way: Way) {
        let from = (self.at, self.size);
        match &mut self.flight {
            Some(f) => f.turn(rect_of(to), way),
            None if from != to => self.flight = Some(Flight::new(rect_of(from), rect_of(to), way)),
            None => {}
        }
    }

    /// Fills the room between the menu bar and the Dock, or goes back to where it was.
    fn zoom(&mut self) {
        let k = self.display.k;
        let all = stand_of(Tile::Fill.rect(area(self.display.work), (LEAST.0 * k, LEAST.1 * k)));
        if self.before.is_some() && self.goal() == all { self.put_back() } else { self.put(Tile::Fill) }
    }

    fn put(&mut self, tile: Tile) {
        self.put_on(tile, self.display);
    }

    fn put_on(&mut self, tile: Tile, display: Display) {
        if self.out.is_some() {
            return;
        }
        let (here, k) = (self.goal(), display.k);
        self.before.get_or_insert(here);
        self.f.placed = true;
        self.send(stand_of(tile.rect(area(display.work), (LEAST.0 * k, LEAST.1 * k))), Way::Tile);
    }

    /// Takes its half in Split View, or goes back to where it was before.
    fn sit(&mut self, to: Option<RECT>) {
        if self.out.is_some() {
            return;
        }
        (self.grab, self.release) = (None, None);
        match to {
            Some(r) => {
                let here = self.goal();
                let (home, _) = *self.seat.get_or_insert((here, self.before));
                self.before.get_or_insert(home);
                self.f.placed = true;
                self.send(stand_of(area(r)), Way::Tile);
            }
            None => {
                if let Some((home, before)) = self.seat.take() {
                    (self.before, self.f.placed) = (before, before.is_some());
                    self.send(home, Way::Tile);
                }
            }
        }
    }

    fn put_back(&mut self) {
        if let Some(home) = self.before.take().filter(|_| self.out.is_none()) {
            self.f.placed = false;
            self.send(home, Way::Tile);
        }
    }

    /// Fills the display, or goes back to exactly where it was (scenes 97 to 100).
    fn toggle_full(&mut self) {
        match self.out.take() {
            Some(home) => {
                self.fullscreen = None;
                self.f.set_full(false);
                // The way begins where it is seen, with the menu bar above it.
                self.at.1 += std::mem::take(&mut self.drop);
                self.send(home, Way::Full);
                // Its shadow lies there already: it comes to light as the window gets smaller.
                self.shaded = None;
                self.cast_shadow(home, false);
                let margin = self.shade.margin;
                self.sheet.pin_shadow(Some((home.0.0 - margin, home.0.1 - margin)));
            }
            None => {
                let home = self.goal();
                self.out = Some(home);
                self.f.set_full(true);
                // The shadow stays where it is, and the window grows over it.
                let margin = self.shade.margin;
                self.sheet.pin_shadow(Some((self.at.0 - margin, self.at.1 - margin)));
                self.send(stand_of(area(self.display.all)), Way::Full);
                if !self.unseen {
                    self.fullscreen = taskbar::Fullscreen::enter(self.sheet.hwnd);
                    full::enter_own(self.sheet.id());
                }
            }
        }
        // An edge-to-edge window may already be exactly the size of its display.
        // No animation means there will be no last frame to remove the corners or unpin the shadow.
        if self.flight.is_none() {
            self.finish_resize();
            if self.out.is_none() { full::leave_own(self.sheet.id()); }
        }
    }

    fn finish_resize(&mut self) {
        self.f.set_corners(if self.out.is_some() { 0.0 } else { 1.0 });
        self.f.moved();
        if self.out.is_none() { self.sheet.pin_shadow(None); }
    }

    /// Moves it on. Returns whether it is under way.
    fn fly(&mut self, dt: f32) -> bool {
        let Some(f) = &mut self.flight else { return false };
        let going = f.step(dt);
        let (stand, way, part) = (stand_of(f.rect()), f.way(), f.part());
        // The glass keeps the part of the wallpaper it had until the window has arrived: making it anew for every
        // picture would take longer than a picture lasts.
        (self.at, self.size) = stand;
        let k = self.display.k;
        self.f.set_size(self.size.0 as f32 / k, self.size.1 as f32 / k);
        if way == Way::Full {
            self.f.set_corners(if self.out.is_some() { 1.0 - part } else { part });
        }
        if self.out.is_none() && (part > 0.5 || self.at.1 - self.display.all.top > (bar::HEIGHT * k) as i32) {
            // From here on there is room for the bar and the Dock.
            full::leave_own(self.sheet.id());
        }
        if !going {
            self.flight = None;
            self.finish_resize();
        }
        true
    }

    /// In full screen it stands below the menu bar for as long as that is there.
    fn make_way(&mut self, bar: i32) {
        let d = self.display.all;
        // Its lower end would be seen on a display below this one.
        let below = || !unsafe { MonitorFromPoint(POINT { x: (d.left + d.right) / 2, y: d.bottom + 1 }, MONITOR_DEFAULTTONULL) }.is_invalid();
        let free = self.out.is_some() && self.flight.is_none();
        let drop = if free && bar > 0 && !below() { bar } else { 0 };
        if drop != self.drop {
            self.drop = drop;
            let at = self.corner();
            let _ = unsafe { SetWindowPos(self.sheet.hwnd, None, at.0, at.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }

    /// The display whose scale it has. One that lies on two of them gets another size with every change, and with that
    /// another part of it is on each: so while it is moved the pointer decides, and at rest it stays with the display it
    /// has until hardly anything of it is there.
    fn next_display(&self) -> Display {
        /// The part of the window that keeps it on a display.
        const KEEPS: f32 = 0.25;
        let moves = self.grab.is_some() && !self.unseen;
        let near = if moves { Display::at_pointer() } else { Display::of(unsafe { MonitorFromWindow(self.sheet.hwnd, MONITOR_DEFAULTTONEAREST) }) };
        let own = self.display.all;
        if near.all == own || moves || share((self.at, self.size), own) < KEEPS {
            return near;
        }
        // Its scale may have changed, or it may be gone.
        Display::of(unsafe { MonitorFromPoint(POINT { x: (own.left + own.right) / 2, y: (own.top + own.bottom) / 2 }, MONITOR_DEFAULTTONEAREST) })
    }

    /// On another display there may be more or fewer pixels to a point. The window keeps its size in points.
    fn follow_display(&mut self) {
        // While an edge is pulled it does not become another one under the pointer.
        if self.flight.is_some() || self.grab.as_ref().is_some_and(|g| g.grip.is_some()) {
            return;
        }
        let d = self.next_display();
        if d == self.display {
            return;
        }
        if self.out.is_some() {
            // The display itself has changed: all of it is filled again.
            self.shade = Shade::new(d.k, self.f.is_active());
            (self.display, self.pane, self.shaded) = (d, None, None);
            let (at, size) = stand_of(area(d.all));
            return self.place(at, size);
        }
        let k = d.k / self.display.k;
        self.display = d;
        self.pane = None;
        self.f.moved();
        if k != 1.0 {
            self.shade = Shade::new(d.k, self.f.is_active());
            self.shaded = None;
            let size = ((self.size.0 as f32 * k).round() as i32, (self.size.1 as f32 * k).round() as i32);
            // The point under the pointer stays there while it is moved.
            let p = pointer();
            let near = |p: i32, at: i32| p - ((p - at) as f32 * k).round() as i32;
            let at = if self.grab.is_some() { (near(p.x, self.at.0), near(p.y, self.at.1)) } else { self.at };
            if let Some(g) = &mut self.grab {
                (g.from, g.at, g.size) = (p, at, size);
            }
            if let Some(r) = &mut self.release {
                r.scale(k);
            }
            self.place(at, size);
        }
    }

    fn draw_shadow(&mut self, loose: bool) {
        // On the way to full screen and back it lies where the window was or will be.
        if self.flight.as_ref().is_some_and(|f| f.way() == Way::Full) {
            return;
        }
        if self.out.is_some() {
            return self.lay_ground();
        }
        self.cast_shadow((self.at, self.size), loose);
    }

    /// The shadow of a window that stands there.
    fn cast_shadow(&mut self, (at, size): Stand, loose: bool) {
        let active = self.f.is_active();
        if self.shaded == Some((size, active)) && (loose || !self.shadow.is_loose()) {
            return;
        }
        if self.shaded.is_none_or(|s| s.1 != active) {
            self.shade = Shade::new(self.display.k, active);
        }
        let m = self.shade.margin;
        let (w, h) = (size.0 + 2 * m, size.1 + 2 * m);
        let old = self.shaded.filter(|s| s.1 == active && s.0.1 > 0 && self.shadow.fits(w, h)).map(|s| s.0);
        if self.shadow.resize(w, h, loose) {
            self.shade.repaint(&mut self.shadow.pixels(), old.map(|(a, b)| (a + 2 * m, b + 2 * m)));
            self.shaded = Some((size, active));
            let end = |a: i32, b: i32| {
                if a == b { i32::MAX } else { (a.min(b) + 2 * m - self.shade.corner).max(0) }
            };
            let kept = old.filter(|_| loose && self.shadow.is_loose()).map(|o| (
                end(o.0, size.0), end(o.1, size.1),
            ));
            self.shadow.show_edges((at.0 - m, at.1 - m), kept);
            self.sheet.set_margin(m);
        } else {
            // Retry on the next frame, even after a change of focus.
            self.shaded = None;
        }
    }

    /// In full screen there is no shadow. In its place there is a strip in the colour of the menu bar behind the window:
    /// the two move on different threads, and the desktop must not be seen between them.
    fn lay_ground(&mut self) {
        let (size, dark) = ((self.size.0, -1), self.f.dark);
        if self.shaded == Some((size, dark)) {
            return;
        }
        let c = bar::ground(dark);
        if self.shadow.resize(size.0, ((bar::HEIGHT + 4.0) * self.display.k) as i32, false) {
            self.shadow.pixels().px.fill([c.2, c.1, c.0, c.3].map(|v| (v * 255.0) as u8));
            self.shadow.show(Some(self.at), None);
            self.sheet.pin_shadow(Some(self.at));
            self.shaded = Some((size, dark));
        }
    }
}

/// Brings a window to the front although the click for it was on the Dock, which never has the keyboard.
fn to_front(h: HWND) {
    unsafe {
        let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let own = GetCurrentThreadId();
        let joined = front != 0 && front != own && AttachThreadInput(own, front, true).as_bool();
        let _ = SetForegroundWindow(h);
        if joined {
            let _ = AttachThreadInput(own, front, false);
        }
    }
}

/// Keeps a thread answering for a while.
fn pump(time: Duration) {
    let start = Instant::now();
    let mut m = MSG::default();
    while start.elapsed() < time {
        unsafe {
            MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;

    /// A finder without a window on the screen, over a folder that is only there for the test.
    struct Trial {
        desk: Desk,
        dir: PathBuf,
    }

    impl Trial {
        fn new(name: &str) -> Trial {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = OleInitialize(None);
            }
            frame::register();
            window::register();
            let dir = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(dir.join("Папка")).unwrap();
            std::fs::write(dir.join("заметка.txt"), "текст").unwrap();
            let mut desk = Desk::new(Arc::default());
            (desk.unseen, desk.prefs, desk.diary) = (true, Prefs::default(), Arc::default());
            desk.open(dir.clone(), None);
            Trial { desk, dir }
        }

        /// Lets it run until something is so; it gives up after some seconds.
        fn until(&mut self, what: &str, mut so: impl FnMut(&mut Desk) -> bool) {
            let start = Instant::now();
            let mut m = MSG::default();
            while !so(&mut self.desk) {
                assert!(start.elapsed() < Duration::from_secs(8), "waited in vain: {what}");
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                }
                self.desk.listen();
                self.desk.frame(1.0 / 144.0);
                std::thread::sleep(Duration::from_millis(3));
            }
        }

        fn press(&mut self, key: Key) {
            let id = self.desk.windows[0].sheet.id();
            self.desk.happened(id, Happening::Key(key, Mods::default()));
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            self.desk.windows.clear();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn computer_shows_actual_drive_space_without_watching_a_virtual_directory() {
        let mut t = Trial::new("drive-overview");
        t.until("the folder", |d| d.windows[0].f.facts().count == 2);
        let id = t.desk.windows[0].sheet.id();
        let chord = Mods { ctrl: true, alt: true, shift: false };
        t.desk.happened(id, Happening::Key(Key::Char('c'), chord));
        let local = t.dir.ancestors().last().unwrap().to_path_buf();
        t.until("the real drive", |d| d.windows[0].f.drives().iter().any(|v| v.path() == local && matches!(v.space, ui::Space::Ready { .. })));
        let f = &t.desk.windows[0].f;
        assert!(f.on_computer() && f.facts().places.contains(&ui::Place::computer()));
        let mut free = 0;
        let mut total = 0;
        unsafe {
            windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&HSTRING::from(local.as_os_str()), Some(&mut free), Some(&mut total), None).unwrap();
        }
        let drive = f.drives().iter().find(|d| d.path() == local).unwrap();
        let ui::Space::Ready { free: shown, total: max } = drive.space else { unreachable!() };
        assert_eq!(max, total);
        assert!(shown <= max && max > 0);
        let expected: Vec<_> = drives::roots().map(|d| d.letter()).collect();
        assert_eq!(f.drives().iter().map(ui::Drive::letter).collect::<Vec<_>>(), expected);
        t.press(Key::F5);
        t.desk.happened(id, Happening::Drives);
        t.desk.frame(0.02);
        t.press(Key::Backspace);
        let folder = t.dir.clone();
        t.until("the original folder", |d| d.windows[0].f.folder() == folder && d.windows[0].f.facts().count == 2);
        assert!(!unsafe { IsWindowVisible(t.desk.windows[0].sheet.hwnd) }.as_bool());
    }

    #[test]
    fn a_folder_is_read_drawn_and_followed() {
        let mut t = Trial::new("desk");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        // The window is solid, and the glass has taken its colours from somewhere.
        t.until("a picture", |d| {
            let p = d.windows[0].sheet.pixels();
            let at = |x: i32, y: i32| p.px[(y * p.stride + x) as usize][3];
            (at(p.w / 2, p.h / 2), at(20, p.h / 2), at(0, 0)) == (255, 255, 0)
        });
        assert!(!unsafe { IsWindowVisible(t.desk.windows[0].sheet.hwnd) }.as_bool());
        std::fs::write(t.dir.join("ещё.txt"), "1").unwrap();
        t.until("the new file", |d| d.windows[0].f.facts().count == 3);
        assert!(!t.desk.windows[0].title.is_empty());
        // The menu bar learns of it only while the window has the keyboard.
        t.desk.publish();
        let old = t.desk.shared.lock().unwrap().front.clone().unwrap();
        assert_eq!(old.1.count, 3);
        t.desk.publish();
        let same = t.desk.shared.lock().unwrap().front.clone().unwrap();
        assert!(Arc::ptr_eq(&old.1, &same.1), "ordinary frames reuse the menu");
        t.desk.windows[0].f.choose_all();
        t.desk.publish();
        let changed = t.desk.shared.lock().unwrap().front.clone().unwrap();
        assert_eq!(changed.1.chosen, 3);
        assert!(!Arc::ptr_eq(&old.1, &changed.1));
    }

    #[test]
    fn a_sidebar_shortcut_is_shared_and_removing_it_never_touches_the_directory() {
        let mut t = Trial::new("desk-favorites");
        let p = t.dir.join("Папка");
        t.until("files", |d| d.windows[0].f.facts().count == 2);
        t.desk.windows[0].f.run(Command::Favorite(p.clone(), true));
        t.desk.act(0);
        t.desk.open(p.clone(), None);
        let count = |d: &Desk| d.windows.iter().map(|w| w.f.facts().places.iter().filter(|x| x.path == p).count()).sum::<usize>();
        assert_eq!(count(&t.desk), 2);
        t.desk.favorite(p.clone(), true);
        assert_eq!(count(&t.desk), 2);
        t.desk.favorite(p.clone(), false);
        assert_eq!(count(&t.desk), 0);
        assert!(p.is_dir());
    }

    #[test]
    fn moving_an_icon_is_shared_by_the_other_window_and_does_not_move_the_file() {
        let mut t = Trial::new("desk-icons");
        let file = t.dir.join("заметка.txt");
        t.desk.open(t.dir.clone(), None);
        t.until("both lists", |d| d.windows.len() == 2 && d.windows.iter().all(|w| w.f.facts().count == 2));
        for w in &mut t.desk.windows {
            w.f.set_view(ui::View::Icons);
            w.f.show_files(std::slice::from_ref(&file));
        }
        let first = &mut t.desk.windows[0].f;
        let r = first.lead_rect().unwrap();
        let m = Mouse { x: r.cx(), y: r.cy(), clicks: 1, mods: ui::Mods::default() };
        first.press(m);
        first.pointer_moved(m.x + 123.0, m.y + 179.0);
        first.release(Mouse { x: m.x + 123.0, y: m.y + 179.0, ..m });
        t.desk.act(0);
        for w in &t.desk.windows {
            assert_eq!(w.f.facts().manual, Some(true));
            let placed = w.f.lead_rect().unwrap();
            assert!((placed.x - r.x - 123.0).abs() < 0.1 && (placed.y - r.y - 179.0).abs() < 0.1);
        }
        t.desk.windows[1].f.run(Command::CleanUp);
        t.desk.act(1);
        assert!(t.desk.windows.iter().all(|w| w.f.facts().manual == Some(false)));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "текст");
        assert_eq!(std::fs::read_dir(t.dir.clone()).unwrap().count(), 2);
    }

    #[test]
    fn tags_follow_a_real_rename_and_undo_across_two_windows_without_touching_data() {
        let mut t = Trial::new("desk-tags");
        let old = t.dir.join("заметка.txt");
        let new = t.dir.join("Итоги.txt");
        let stamp = std::fs::metadata(&old).unwrap().modified().unwrap();
        t.desk.open(t.dir.clone(), None);
        t.until("both lists", |d| d.windows.len() == 2 && d.windows.iter().all(|w| w.f.facts().count == 2));
        for w in &mut t.desk.windows {
            w.f.show_files(std::slice::from_ref(&old));
        }
        t.desk.windows[0].f.run(Command::Tag(Some(ui::Tag::Green)));
        t.desk.act(0);
        assert!(t.desk.windows.iter().all(|w| w.f.facts().tags == (ui::Tag::Green.bit(), true)));
        assert_eq!(std::fs::metadata(&old).unwrap().modified().unwrap(), stamp);
        let id = t.desk.windows[0].sheet.id();
        t.desk.work(id, Job::Rename { path: old.clone(), name: "Итоги.txt".into() }, None);
        let selected = |d: &Desk, p: &Path| d.windows[0].f.chosen().first().is_some_and(|e| e.path == p && d.tags.bits(e) == ui::Tag::Green.bit());
        t.until("tagged new name", |d| selected(d, &new));
        t.desk.work(id, Job::Undo, None);
        t.until("tagged restored name", |d| selected(d, &old));
        assert_eq!(std::fs::read_to_string(old).unwrap(), "текст");
    }

    #[test]
    fn a_watched_file_refreshes_its_preview_and_rejects_late_answers() {
        let mut t = Trial::new("desk-preview");
        let path = t.dir.join("заметка.txt");
        t.until("the folder", |d| d.windows[0].f.facts().count == 2);
        t.desk.windows[0].f.show_files(std::slice::from_ref(&path));
        t.desk.act(0);
        let shows = |d: &Desk, word: &str| d.windows[0].f.preview().is_some_and(|p| p.lines.iter().any(|line| line.contains(word)));
        t.until("first text", |d| shows(d, "текст"));
        let w = &t.desk.windows[0];
        let (id, before, stale) = (w.sheet.id(), w.preview_request, w.f.preview().unwrap().clone());
        std::fs::write(&path, "обновлённое содержимое").unwrap();
        t.until("new text", |d| shows(d, "обновлённое"));
        assert_ne!(before, t.desk.windows[0].preview_request);
        t.desk.heard(News::Picture(pictures::Tell::Preview(id, before, Box::new(stale))));
        assert!(shows(&t.desk, "обновлённое"));
    }

    #[test]
    fn a_file_gets_its_new_name_on_the_disk() {
        let mut t = Trial::new("desk-rename");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        t.press(Key::Down);
        assert_eq!(t.desk.windows[0].f.chosen()[0].name, "заметка.txt");
        t.until("the preview", |d| d.windows[0].f.preview().is_some_and(|p| p.lines == ["текст"]));
        t.press(Key::F2);
        let id = t.desk.windows[0].sheet.id();
        "итоги".chars().for_each(|c| t.desk.happened(id, Happening::Letter(c)));
        t.press(Key::Enter);
        let new = t.dir.join("итоги.txt");
        t.until("the new name on the disk", |_| new.exists());
        t.until("the new name in the window", |d| d.windows[0].f.chosen().first().is_some_and(|e| e.name == "итоги.txt"));
        assert_eq!(t.desk.windows[0].f.undo.as_deref(), Some("переименование"));
        t.desk.windows[0].f.run(Command::Undo);
        t.desk.act(0);
        let old = t.dir.join("заметка.txt");
        t.until("the old name again", |_| old.exists() && !new.exists());
    }

    #[test]
    fn a_file_can_be_carried_from_one_window_to_another() {
        use windows::Win32::System::Ole::*;
        use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
        let mut t = Trial::new("desk-carry");
        let (dir, file) = (t.dir.clone(), t.dir.join("заметка.txt"));
        t.desk.open(dir.join("Папка"), None);
        t.until("both folders", |d| d.windows[0].f.facts().count == 2 && d.windows[1].f.facts().count == 0);
        t.desk.windows[1].f.set_view(ui::View::Icons);
        t.desk.frame(0.01);
        let (id, at, k) = (t.desk.windows[1].sheet.id(), t.desk.windows[1].corner(), t.desk.windows[1].display.k);
        let place = POINTL { x: at.0 + (t.desk.windows[1].f.size().0 * 0.6 * k) as i32, y: at.1 + (t.desk.windows[1].f.size().1 * 0.6 * k) as i32 };
        // What Windows does while it keeps this thread: no mouse is involved.
        let (target, data) = (clip::target(HWND(id as *mut _)), clip::data_of(std::slice::from_ref(&file)).unwrap());
        let over = || {
            let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
            unsafe { target.DragOver(MODIFIERKEYS_FLAGS(0), place, &mut e) }.unwrap();
            e
        };
        let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe { target.DragEnter(&data, MODIFIERKEYS_FLAGS(0), place, &mut e) }.unwrap();
        assert_eq!((e, over()), (DROPEFFECT_NONE, DROPEFFECT_NONE), "the window has not been asked");
        let desk = std::mem::replace(&mut t.desk, Desk::new(Arc::default()));
        t.desk = clip::while_carried(desk, || {
            assert_eq!(over(), DROPEFFECT_MOVE);
            let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            unsafe { target.Drop(&data, MODIFIERKEYS_FLAGS(0), place, &mut e) }.unwrap();
            assert_eq!(e, DROPEFFECT_COPY, "the finder moves it itself");
        });
        t.until("the file there", |_| dir.join("Папка\\заметка.txt").exists() && !file.exists());
        t.until("the window knows", |d| d.windows[1].f.facts().count == 1 && d.windows[0].f.facts().count == 1);
    }

    #[test]
    fn a_key_that_is_held_does_nothing_twice() {
        let mut t = Trial::new("desk-held");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        t.press(Key::Down);
        let (id, h) = (t.desk.windows[0].sheet.id(), t.desk.windows[0].sheet.hwnd);
        frame::take();
        let held = |vk: u16| {
            unsafe { SendMessageW(h, WM_KEYDOWN, Some(WPARAM(vk as usize)), Some(LPARAM(1 << 30))) };
            match frame::take().as_slice() {
                &[(window, Happening::Held(key, _))] if window == id => key,
                other => panic!("unexpected repeat event: {other:?}"),
            }
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_RETURN};
        assert_eq!((held(VK_DELETE.0), held(VK_RETURN.0)), (Key::Delete, Key::Enter));
        t.desk.happened(id, Happening::Held(Key::Enter, Mods::default()));
        assert!(!t.desk.windows[0].f.is_typing());
        t.press(Key::Enter);
        assert!(t.desk.windows[0].f.is_typing());
        // Among letters they do go on.
        let long = t.desk.windows[0].f.facts().count;
        t.press(Key::End);
        (0..30).for_each(|_| t.desk.happened(id, Happening::Held(Key::Backspace, Mods::default())));
        t.desk.happened(id, Happening::Held(Key::Enter, Mods::default()));
        assert!(t.desk.windows[0].f.is_typing() && long == 2);
        t.press(Key::Escape);
        t.desk.happened(id, Happening::Held(Key::Down, Mods::default()));
        assert_eq!(t.desk.windows[0].f.chosen()[0].name, "Папка", "and they walk through the files");
    }

    #[test]
    fn a_queued_shift_arrow_extends_only_its_own_selection() {
        let mut t = Trial::new("desk-key-modifiers");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        let id = t.desk.windows[0].sheet.id();
        let plain = Mods::default();
        let shift = Mods { shift: true, ..plain };
        let queue = [
            Happening::Key(Key::Down, plain),
            Happening::Held(Key::Down, shift),
            Happening::Held(Key::Up, plain),
            Happening::Held(Key::Down, plain),
        ];
        for (event, expected) in queue.into_iter().zip([1, 2, 1, 1]) {
            t.desk.happened(id, event);
            assert_eq!(t.desk.windows[0].f.chosen().len(), expected);
        }
        assert_eq!(t.desk.windows[0].f.chosen()[0].name, "Папка");
    }

    #[test]
    fn a_window_at_rest_needs_no_frames() {
        let mut t = Trial::new("desk-rest");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        // Runs until nothing moves, and tells how many of the frames after that wanted another one at once.
        let busy = |t: &mut Trial| {
            (0..400).for_each(|_| _ = (t.desk.listen(), t.desk.frame(1.0 / 144.0)));
            (0..144).filter(|_| t.desk.frame(1.0 / 144.0)).count()
        };
        assert_eq!(busy(&mut t), 0);
        // The caret in the field for the search only needs them while it fades and comes back.
        t.desk.windows[0].f.run(Command::Find);
        let n = busy(&mut t);
        assert!((40..75).contains(&n), "{n} of 144");
        t.desk.windows[0].f.set_active(false);
        assert_eq!(busy(&mut t), 0, "in a window behind it stands still");
        // One that lies in the Dock is not drawn, whatever happens to it.
        let h = t.desk.windows[0].sheet.hwnd;
        unsafe { SetWindowLongPtrW(h, GWL_STYLE, GetWindowLongPtrW(h, GWL_STYLE) | WS_MINIMIZE.0 as isize) };
        assert!(unsafe { IsIconic(h) }.as_bool());
        t.desk.windows[0].f.set_active(true);
        t.desk.windows[0].f.run(Command::Find);
        assert_eq!(busy(&mut t), 0, "it is minimized");
    }

    #[test]
    fn the_last_window_can_close_while_a_file_operation_finishes() {
        let mut t = Trial::new("desk-drain");
        let window = t.desk.windows[0].sheet.id();
        let path = t.dir.join("заметка.txt");
        t.desk.work(window, Job::Rename { path, name: "готово.txt".into() }, None);
        t.desk.happened(window, Happening::Close);
        t.desk.frame(0.01);
        assert!(t.desk.windows.is_empty() && t.desk.working == 1);
        t.until("the pending rename", |d| d.working == 0);
        assert_eq!(std::fs::read_to_string(t.dir.join("готово.txt")).unwrap(), "текст");
        assert!(t.desk.beat.is_none() && t.desk.paper.is_none());
    }

    #[test]
    fn closing_the_last_window_frees_everything() {
        let mut t = Trial::new("desk-close");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        let id = t.desk.windows[0].sheet.id();
        t.desk.happened(id, Happening::Close);
        t.desk.frame(0.01);
        assert!(t.desk.windows.is_empty() && t.desk.text.is_none() && t.desk.pictures.is_none());
        assert!(t.desk.warm.is_none() && t.desk.beat.is_none());
        assert!(!unsafe { IsWindow(Some(HWND(id as *mut _))) }.as_bool());
    }

    #[test]
    fn a_folder_of_the_explorer_is_shown_with_its_files() {
        let mut t = Trial::new("desk-instead");
        std::fs::write(t.dir.join(".скрытый"), "1").unwrap();
        // The window that has the folder already is taken again.
        let dir = t.dir.clone();
        assert_eq!((t.desk.instead(Some(dir.clone())), t.desk.windows.len()), (Some(0), 1));
        assert_eq!((t.desk.instead(Some(dir.join("Папка"))), t.desk.windows.len()), (Some(1), 2));
        let id = t.desk.windows[0].sheet.id();
        t.desk.asked(Ask::Choice(id, vec![dir.join("заметка.txt"), dir.join("Папка")]));
        t.until("the two files", |d| d.windows[0].f.chosen().len() == 2);
        // A hidden one is shown because it was asked for, and that is not kept for the next window.
        t.desk.asked(Ask::Choice(id, vec![dir.join(".скрытый")]));
        t.until("the hidden one", |d| d.windows[0].f.chosen().first().is_some_and(|e| e.name == ".скрытый"));
        t.desk.happened(id, Happening::Close);
        t.desk.frame(0.01);
        assert!(!t.desk.prefs.order.hidden && t.desk.windows.len() == 1);
    }

    /// Runs until no window is under way, and tells how large the first one was in every frame.
    fn fly(t: &mut Trial) -> Vec<(i32, i32)> {
        let mut sizes = Vec::new();
        t.desk.act(0);
        for _ in 0..2000 {
            t.desk.frame(1.0 / 144.0);
            sizes.push(t.desk.windows[0].size);
            if t.desk.windows.iter().all(|w| w.flight.is_none()) {
                return sizes;
            }
        }
        panic!("it never arrives");
    }

    fn alpha(t: &mut Trial, x: i32, y: i32) -> u8 {
        let p = t.desk.windows[0].sheet.pixels();
        p.px[(y * p.stride + x) as usize][3]
    }

    #[test]
    fn double_click_covers_every_row_even_when_the_dock_has_reserved_space() {
        let mut t = Trial::new("desk-click-full");
        let (screen, id, home, k) = {
            let w = &mut t.desk.windows[0];
            w.display.work.bottom = w.display.all.bottom - 72;
            (w.display.all, w.sheet.id(), (w.at, w.size), w.display.k)
        };
        let click = |t: &mut Trial| {
            let (x, y) = ((121.0 * k) as i32, (25.0 * k) as i32);
            t.desk.happened(id, Happening::Down(x, y, 2, Mods::default()));
            t.desk.happened(id, Happening::Up(x, y, Mods::default()));
            fly(t);
        };
        click(&mut t);
        let full = stand_of(area(screen));
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), full);
        let surface = t.desk.windows[0].sheet.pixels();
        for y in (full.1.1 - 72)..full.1.1 {
            let row = (y * surface.stride) as usize;
            assert!(surface.px[row..row + full.1.0 as usize].iter().all(|px| px[3] == 255), "transparent row {y}");
        }
        click(&mut t);
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), home);
        let w = &mut t.desk.windows[0];
        w.place(full.0, full.1);
        w.toggle_full();
        assert!(w.flight.is_none() && w.out.is_some());
        w.toggle_full();
        assert!(w.flight.is_none() && w.out.is_none() && w.is_loose());
    }

    #[test]
    fn full_screen_is_all_of_the_display_and_the_way_back_exact() {
        let mut t = Trial::new("desk-full");
        t.until("the files", |d| d.windows[0].f.facts().count == 2);
        let home = (t.desk.windows[0].at, t.desk.windows[0].size);
        let all = stand_of(area(t.desk.windows[0].display.all));
        t.desk.windows[0].f.run(Command::FullScreen);
        let sizes = fly(&mut t);
        let w = &t.desk.windows[0];
        assert_eq!((w.at, w.size), all);
        assert!(sizes.windows(2).all(|s| s[1].0 >= s[0].0 && s[1].1 >= s[0].1) && sizes.len() > 40, "it grows all the way: {}", sizes.len());
        assert!(w.f.facts().full && !w.is_loose());
        // What Windows has is what is shown.
        let mut r = RECT::default();
        unsafe { GetWindowRect(w.sheet.hwnd, &mut r) }.unwrap();
        assert_eq!(stand_of(area(r)), all);
        assert_eq!(alpha(&mut t, 0, 0), 255, "no corners");
        assert_eq!(alpha(&mut t, all.1.0 - 1, all.1.1 - 1), 255);
        // It cannot be put next to others from here, or be moved.
        t.desk.windows[0].f.run(Command::Put(Tile::Left));
        t.desk.does(0, Act::Grab);
        t.desk.act(0);
        assert!(t.desk.windows[0].flight.is_none() && t.desk.windows[0].grab.is_none());
        t.press(Key::Escape);
        fly(&mut t);
        let w = &t.desk.windows[0];
        assert_eq!((w.at, w.size), home);
        assert!(!w.f.facts().full && w.is_loose() && w.before.is_none());
        assert_eq!(alpha(&mut t, 0, 0), 0);
    }

    #[test]
    fn a_window_let_go_at_an_edge_takes_its_place_and_finds_back() {
        let mut t = Trial::new("desk-edge");
        let home = (t.desk.windows[0].at, t.desk.windows[0].size);
        let id = t.desk.windows[0].sheet.id();
        t.desk.does(0, Act::Grab);
        t.desk.act(0);
        assert_eq!(t.desk.windows[0].taken, Some(home));
        // It has been dragged to the edge, and is let go there.
        t.desk.windows[0].place((home.0.0 - 300, home.0.1 + 40), home.1);
        t.desk.windows[0].grab = None;
        t.desk.happened(id, Happening::Place(Tile::Left));
        fly(&mut t);
        let d = Display::at_pointer();
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), stand_of(Tile::Left.rect(area(d.work), (LEAST.0 * d.k, LEAST.1 * d.k))));
        t.desk.windows[0].f.run(Command::PutBack);
        fly(&mut t);
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), home);
    }

    #[test]
    fn a_change_of_mind_on_the_way_to_full_screen_leads_home() {
        let mut t = Trial::new("desk-turn");
        let home = (t.desk.windows[0].at, t.desk.windows[0].size);
        t.desk.windows[0].put(Tile::Left);
        fly(&mut t);
        let half = (t.desk.windows[0].at, t.desk.windows[0].size);
        t.desk.windows[0].toggle_full();
        (0..12).for_each(|_| {
            t.desk.frame(1.0 / 144.0);
        });
        let there = t.desk.windows[0].size;
        assert!(there.0 > half.1.0);
        t.desk.windows[0].toggle_full();
        t.desk.frame(1.0 / 144.0);
        let next = t.desk.windows[0].size;
        assert!((next.0 - there.0).abs() < there.0 / 10, "no jump: {there:?} {next:?}");
        fly(&mut t);
        // It goes back to the half, and from there to where it was at first.
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), half);
        t.desk.windows[0].f.run(Command::PutBack);
        fly(&mut t);
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), home);
    }

    #[test]
    fn places_are_in_the_room_between_the_bar_and_the_dock() {
        let mut t = Trial::new("desk-tiles");
        let home = (t.desk.windows[0].at, t.desk.windows[0].size);
        let work = area(t.desk.windows[0].display.work);
        for tile in [Tile::Left, Tile::Right, Tile::TopRight, Tile::Fill] {
            t.desk.windows[0].f.run(Command::Put(tile));
            fly(&mut t);
            let w = &t.desk.windows[0];
            let k = w.display.k;
            assert_eq!((w.at, w.size), stand_of(tile.rect(work, (LEAST.0 * k, LEAST.1 * k))), "{tile:?}");
        }
        assert_eq!(alpha(&mut t, 0, 0), 0, "it keeps its corners (scene 94)");
        // The button for that goes back now.
        t.desk.windows[0].f.run(Command::Zoom);
        fly(&mut t);
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), home);
        // Two windows of the finder share the display.
        let dir = t.dir.clone();
        t.desk.open(dir, None);
        t.desk.arrange(1, Group::Halves);
        fly(&mut t);
        let stand = |w: &Window| (w.at, w.size);
        let half = |tile: Tile| stand_of(tile.rect(work, (0.0, 0.0)));
        assert_eq!((stand(&t.desk.windows[1]), stand(&t.desk.windows[0])), (half(Tile::Left), half(Tile::Right)));
    }

    #[test]
    fn in_full_screen_it_makes_way_for_the_menu_bar() {
        let mut t = Trial::new("desk-bar");
        let own = t.desk.windows[0].display.all;
        // Something comes down on another display too.
        t.desk.bars = vec![((own.left - 5000, own.top), 26), ((own.left, own.top), 39)];
        t.desk.frame(1.0 / 144.0);
        assert_eq!(t.desk.windows[0].drop, 0, "an ordinary window does not care");
        t.desk.windows[0].f.run(Command::FullScreen);
        fly(&mut t);
        t.desk.frame(1.0 / 144.0);
        let w = &t.desk.windows[0];
        let free = unsafe { MonitorFromPoint(POINT { x: (w.display.all.left + w.display.all.right) / 2, y: w.display.all.bottom + 1 }, MONITOR_DEFAULTTONULL) }.is_invalid();
        let mut r = RECT::default();
        unsafe { GetWindowRect(w.sheet.hwnd, &mut r) }.unwrap();
        assert_eq!((w.drop, r.top - w.display.all.top), if free { (39, 39) } else { (0, 0) });
        let before = w.out.unwrap();
        t.press(Key::F11);
        fly(&mut t);
        assert_eq!((t.desk.windows[0].at, t.desk.windows[0].size), before);
    }

    #[test]
    fn a_window_between_two_displays_does_not_waver() {
        let mut t = Trial::new("desk-displays");
        let main = Display::of(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) });
        let a = main.all;
        let (cx, cy) = ((a.left + a.right) / 2, (a.top + a.bottom) / 2);
        let beside = [(a.right + 20, cy), (a.left - 20, cy), (cx, a.bottom + 20), (cx, a.top - 20)];
        let other = beside.into_iter().map(|(x, y)| unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }).find(|m| !m.is_invalid()).map(Display::of);
        let Some(other) = other else { return eprintln!("there is only one display") };
        let start = t.desk.windows[0].f.size();
        // Moved in small steps from the middle of one display to that of the other and back, and left to itself at each.
        let there = ((other.all.left + other.all.right) / 2, (other.all.top + other.all.bottom) / 2);
        let mut changes = 0;
        for i in (0..=40).chain((0..40).rev()) {
            let w = &mut t.desk.windows[0];
            let (dx, dy) = ((there.0 - cx) * i / 40, (there.1 - cy) * i / 40);
            w.place((cx - w.size.0 / 2 + dx, cy - w.size.1 / 2 + dy), w.size);
            t.desk.frame(1.0 / 144.0);
            let first = t.desk.windows[0].display.all;
            t.desk.frame(1.0 / 144.0);
            let mut last = t.desk.windows[0].display.all;
            changes += i32::from(first != last);
            for _ in 0..4 {
                t.desk.frame(1.0 / 144.0);
                assert_eq!(t.desk.windows[0].display.all, last, "step {i}: it does not go to and fro");
                last = t.desk.windows[0].display.all;
            }
            let w = &t.desk.windows[0];
            let size = (w.size.0 as f32 / w.display.k, w.size.1 as f32 / w.display.k);
            assert!((size.0 - start.0).abs() < 4.0 && (size.1 - start.1).abs() < 4.0, "step {i}: {size:?} and not {start:?}");
            assert!(i != 40 || w.display.all == other.all, "in the end it belongs to the other one");
        }
        assert!(changes <= 2 && t.desk.windows[0].display.all == main.all);
        println!("{} and {} pixels to a point", main.k, other.k);
    }

    #[test]
    fn a_path_is_shown_as_the_user_knows_it() {
        assert_eq!(plain(Path::new("\\\\?\\C:\\Папка")), Path::new("C:\\Папка"));
        assert_eq!(plain(Path::new("\\\\?\\UNC\\nas\\фото")), Path::new("\\\\nas\\фото"));
        assert_eq!(plain(Path::new("D:\\а")), Path::new("D:\\а"));
    }

    /// `cargo test --profile quick --lib -- --ignored --nocapture how_long_a_frame_takes`
    #[test]
    #[ignore]
    fn how_long_a_frame_takes() {
        let mut t = Trial::new("desk-speed");
        for i in 0..400 {
            std::fs::write(t.dir.join(format!("Документ номер {i} с длинным названием.txt")), "1").unwrap();
        }
        t.until("the files", |d| d.windows[0].f.facts().count == 402);
        t.until("the icons", |d| !d.windows[0].f.step(0.05));
        let k = t.desk.windows[0].display.k;
        println!("{} pixels to 1 point", k);
        let time = |what: &str, desk: &mut Desk, f: &mut dyn FnMut(&mut Window, i32)| {
            let mut all: Vec<f64> = (0..60)
                .map(|i| {
                    let start = Instant::now();
                    f(&mut desk.windows[0], i);
                    desk.frame(1.0 / 144.0);
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            all.sort_by(f64::total_cmp);
            // Other programs get in the way: the quick ones tell more about the finder than the slow ones.
            println!("{what:<34} {:.2} ms, half of them within {:.2}, worst {:.2}", all[6], all[30], all[59]);
        };
        for (name, size) in [("ordinary window", (1840, 1120)), ("all of a 4K display", (3840, 2000))] {
            println!("{name}");
            for view in [ui::View::Columns, ui::View::List, ui::View::Icons] {
                t.desk.windows[0].f.set_view(view);
                t.desk.windows[0].place((-20000, -20000), size);
                time(&format!("  {view:?}, scrolling"), &mut t.desk, &mut |w, _| w.f.wheel(300.0, 300.0, 0.0, 0.3));
            }
            time("  moving the window", &mut t.desk, &mut |w, i| {
                w.at.0 -= i;
                w.f.moved();
            });
            let held = || Some(Grab { from: pointer(), at: (0, 0), size, grip: Some(Grip { x: 1, y: 0 }) });
            time("  pulling the right edge", &mut t.desk, &mut |w, i| {
                w.grab = held();
                w.place(w.at, (size.0 - i * 2, size.1));
            });
            time("  pulling the corner", &mut t.desk, &mut |w, i| {
                w.grab = held();
                w.place(w.at, (size.0 - i * 2, size.1 - i));
            });
            t.desk.windows[0].grab = None;
        }
        // The real way to all of the display and back, every frame of it.
        println!("full screen");
        for view in [ui::View::Columns, ui::View::List] {
            t.desk.windows[0].f.set_view(view);
            let (at, size) = ((200, 150), (1840, 1120));
            t.desk.windows[0].place(at, size);
            t.desk.frame(0.01);
            for what in ["to full screen", "and back", "to the left half"] {
                match what {
                    "to the left half" => t.desk.windows[0].put(Tile::Left),
                    _ => t.desk.windows[0].toggle_full(),
                }
                let mut all = Vec::new();
                while t.desk.windows[0].flight.is_some() {
                    let start = Instant::now();
                    t.desk.frame(1.0 / 144.0);
                    all.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                let last = all.pop().unwrap_or(0.0);
                all.sort_by(f64::total_cmp);
                println!("  {view:?}, {what:<20} {} frames, {:.2} ms, half of them within {:.2}, worst {:.2}, the last one {last:.2}", all.len(), all[all.len() / 10], all[all.len() / 2], all[all.len() - 1]);
            }
        }
    }

    #[test]
    fn a_window_finds_its_display() {
        let d = Display::at_pointer();
        assert!(d.k >= 0.5 && d.size().0 > 300.0 && d.work.right > d.work.left);
    }
}
