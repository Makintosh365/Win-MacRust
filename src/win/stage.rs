//! Stage Manager on the real desktop. Who is where, how the strip looks and how everything moves is in `ui/stage.rs`.
//!
//! A window that is not on the stage is minimized: Windows can bring that back by itself, whatever becomes of Orchard. What
//! is seen of it in the strip, and what flies, are photographs (`genie::portrait`), drawn with the graphics card. So nothing
//! is ever moved out of sight or hidden, and a window comes back to the place that Windows remembers.
//!
//! Two windows of ours let the mouse through: `ground` with the strip lies behind all windows, or in front of them while the
//! pointer has called it, and `air` covers the display while something flies. The clicks go to a third one, `mask`, which has
//! a picture that nobody can see, only where there are stacks: between them the desktop can be clicked.
//!
//! Neither change may be seen. Before a window is minimized its photograph lies on it, and it is restored behind the
//! photograph that has just arrived in its place; that melts away once the window has drawn itself.
//!
//! A thread of its own does it. It is started when Stage Manager is switched on for the first time, and sleeps until Windows
//! says that something has happened to a window or the pointer comes to the strip.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::ID3D11RenderTargetView;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DWMWA_CLOAKED, DwmGetWindowAttribute, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE, WaitForSingleObjectEx};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};

use super::genie::{self, Card, Shot, Stage as Surface};
use super::warp::tilt::{Drawn, Shadow, Tilter};
use super::warp::{self, Picture};
use super::window::{self, Event, Input, Layer};
use super::worker::Look;
use super::{apps, beat, config, corner, cursor, full, held, snap, trace};
use crate::gfx::canvas::{Canvas, Rect};
use crate::ui::stage::{self as ui, Carried, Group, Groups, Light, Member, Motion, Pose, Quad, Shade, Stack, Way};

/// How long photographs may take before windows go without: at any time, and right after the start, when there are many.
const PATIENCE: Duration = Duration::from_millis(260);
const PATIENCE_AT_FIRST: Duration = Duration::from_millis(900);
/// Windows needs so long until what was drawn is surely on the display.
const SHOWN: Duration = Duration::from_millis(17);
/// A window that has not done by then what it was asked for is not waited for.
const TOO_LATE: Duration = Duration::from_millis(800);
/// A program that was only busy may still do it so long after that.
const VERY_LATE: Duration = Duration::from_secs(20);
/// A window is restored when its photograph is as near to its place as this, in points.
const LAND: f32 = 5.0;
/// For how long the photograph stays in front of a window that is back, for one through which the wallpaper shines too, and how
/// long it takes to melt away then.
const SETTLE: f32 = 0.06;
const COLOUR: f32 = 0.36;
const MELT: f32 = 0.09;
/// A photograph of a window that can be seen is good for this long.
const FRESH: Duration = Duration::from_secs(4);
/// Windows are counted so long after something has happened to one, and after one has moved.
const SOON: Duration = Duration::from_millis(40);
const CALM: Duration = Duration::from_millis(140);
/// A program that has just been started may bring its window to the front as late as this after it can be seen.
const LATE: Duration = Duration::from_secs(4);
/// How long the pointer has to stay at the edge of the display to call the strip.
const DWELL: Duration = Duration::from_millis(90);
/// How often the pointer is looked at while it is on the strip.
const NAP: u32 = 12;
/// Photographs that are only kept at hand go after this time.
const LINGER: Duration = Duration::from_secs(3);
/// The pointer has to go this far with the button down, in points, before a click becomes a drag.
const START: f32 = 6.0;
/// The longer side of the pictures in the strip, in pixels.
const SMALL: u32 = 900;
/// So many photographs are taken at a time.
const CAMERAS: usize = 3;
/// When the icons of a stack appear that is on its way into the strip, and how long that takes.
const ICON_WAIT: f32 = 0.12;
const ICON_FADE: f32 = 0.08;

/// Sent to the thread: a window of the strip is to come to the front, and one of the finder is being dragged.
const WM_SHOW: u32 = WM_APP + 1;
const WM_PULL: u32 = WM_APP + 2;
/// Something else fills a display from now on.
const WM_FULL: u32 = WM_APP + 3;

type Looks = Arc<HashMap<String, Look>>;

enum Ask {
    On(bool),
    /// The names and icons of the programs.
    Looks(Looks),
    /// The displays or the room on them have changed.
    Display,
    Quit,
}

/// What the desk has of it.
pub struct Host {
    on: bool,
    looks: Looks,
    ask: Option<Sender<Ask>>,
    work: Option<JoinHandle<()>>,
    /// Some point of the display it is for.
    spot: (i32, i32),
}

static THREAD: AtomicU32 = AtomicU32::new(0);
/// The windows that were minimized here and nowhere else.
static KEPT: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn kept() -> std::sync::MutexGuard<'static, Vec<isize>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a window is in the strip. It is minimized, but not into the Dock.
pub fn keeps(window: isize) -> bool {
    kept().contains(&window)
}

fn post(message: u32, window: isize) -> bool {
    let thread = THREAD.load(SeqCst);
    thread != 0 && unsafe { PostThreadMessageW(thread, message, WPARAM(window as usize), LPARAM(0)) }.is_ok()
}

/// Of windows that are to come to the front, the first one on top, those that somebody else has to restore. If the first one
/// is in the strip its group takes the stage, and the others that are there stay there.
pub fn pick(windows: &[isize]) -> Vec<isize> {
    let inside: Vec<bool> = windows.iter().map(|w| keeps(*w)).collect();
    if inside.first() == Some(&true) {
        // Without that thread they are minimized like any others.
        return if post(WM_SHOW, windows[0]) { Vec::new() } else { windows.to_vec() };
    }
    windows.iter().zip(inside).filter(|(_, i)| !i).map(|(w, _)| *w).collect()
}

/// Something else fills a display from now on, or nothing any more.
pub fn full_changed() {
    post(WM_FULL, 0);
}

/// A window of Orchard's own finder is being dragged: Windows does not tell about those.
pub fn pulled(window: isize) {
    post(WM_PULL, window);
}

impl Host {
    /// `spot` is a point of the display it is for.
    pub fn new(on: bool, spot: (i32, i32)) -> Host {
        let mut h = Host { on: false, looks: Looks::default(), ask: None, work: None, spot };
        if on {
            h.switch();
        }
        h
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    fn switch(&mut self) {
        self.on = !self.on;
        if self.ask.is_none() && self.on {
            let (ask, asked) = channel();
            let spot = self.spot;
            self.work = std::thread::Builder::new().name("stage".into()).spawn(move || work(asked, spot)).ok();
            let _ = ask.send(Ask::Looks(self.looks.clone()));
            self.ask = Some(ask);
        }
        self.send(Ask::On(self.on));
    }

    /// Switches it on or off, and remembers that.
    pub fn toggle(&mut self) {
        self.switch();
        let on = if self.on { "yes" } else { "no" };
        super::actions::aside(move || config::Pen::new().write(vec![("stage_manager", on)]));
    }

    fn send(&self, a: Ask) {
        if let Some(ask) = &self.ask {
            let _ = ask.send(a);
            post(WM_NULL, 0);
        }
    }

    pub fn look(&mut self, looks: &Looks) {
        if !Arc::ptr_eq(looks, &self.looks) {
            self.looks = looks.clone();
            self.send(Ask::Looks(looks.clone()));
        }
    }

    pub fn refresh(&self) {
        self.send(Ask::Display);
    }
}

impl Drop for Host {
    /// Every window is back before this returns.
    fn drop(&mut self) {
        self.send(Ask::Quit);
        if let Some(w) = self.work.take() {
            let _ = w.join();
        }
    }
}

thread_local! {
    static HEARD: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    // The parts of windows appear and go all the time.
    let is_part = || matches!(event, EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE) && unsafe { GetAncestor(h, GA_ROOT) } != h;
    if object == OBJID_WINDOW.0 && child == 0 && !is_part() {
        HEARD.with_borrow_mut(|v| {
            if v.last() != Some(&(event, h.0 as isize)) {
                v.push((event, h.0 as isize));
            }
        });
    }
}

fn work(asked: Receiver<Ask>, spot: (i32, i32)) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), SeqCst);
    }
    window::register();
    let (mut keeper, mut looks): (Option<Keeper>, Looks) = (None, Looks::default());
    'all: loop {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            let id = m.wParam.0 as isize;
            match (m.message, &mut keeper) {
                (WM_SHOW, Some(k)) if m.hwnd.is_invalid() => k.show(id),
                (WM_PULL, Some(k)) if m.hwnd.is_invalid() => k.is_pulled(id),
                (WM_FULL, Some(k)) if m.hwnd.is_invalid() => {
                    k.show_edge();
                    k.scan_in(SOON);
                }
                _ => {
                    unsafe { DispatchMessageW(&m) };
                }
            }
        }
        loop {
            match asked.try_recv() {
                Ok(Ask::On(true)) => match &mut keeper {
                    Some(k) => k.stay(),
                    // Without a graphics card that can do this nothing happens at all.
                    None => keeper = Keeper::new(spot, looks.clone(), None).ok(),
                },
                Ok(Ask::On(false)) => keeper.iter_mut().for_each(Keeper::leave),
                Ok(Ask::Looks(l)) => {
                    looks = l;
                    keeper.iter_mut().for_each(|k| k.dress(looks.clone()));
                }
                Ok(Ask::Display) => keeper.iter_mut().for_each(Keeper::measure),
                Ok(Ask::Quit) | Err(TryRecvError::Disconnected) => {
                    keeper.iter_mut().for_each(Keeper::end);
                    break 'all;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        let wait = keeper.as_mut().map_or(INFINITE, Keeper::step);
        if keeper.as_ref().is_some_and(Keeper::is_over) {
            keeper = None;
            continue;
        }
        if wait > 0 {
            unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
    THREAD.store(0, SeqCst);
}

fn hwnd(id: isize) -> HWND {
    HWND(id as *mut _)
}

fn is_iconic(id: isize) -> bool {
    unsafe { IsIconic(hwnd(id)) }.as_bool()
}

fn whole_of(id: isize) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd(id), &mut r) }.ok().map(|_| r)
}

/// Whether the button that drags is down.
fn is_held() -> bool {
    held(VK_LBUTTON)
}

/// Puts a window of ours somewhere in the order of all windows, and shows it there if it is not to be seen yet.
fn lie(own: HWND, after: HWND, shown: bool) {
    let show = if shown { SWP_SHOWWINDOW } else { SET_WINDOW_POS_FLAGS(0) };
    let _ = unsafe { SetWindowPos(own, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | show) };
}

/// Puts it right behind all that is always on top.
fn lie_in_front(own: HWND, shown: bool) {
    lie(own, HWND_TOPMOST, false);
    lie(own, last_on_top(), shown);
}

/// The last one of the windows that are always on top: right behind it one of ours covers all ordinary windows, but neither
/// the Dock nor what the user has pinned.
fn last_on_top() -> HWND {
    let (mut last, mut ordinary) = (HWND_TOPMOST, 0);
    for h in genie::in_order().filter(|h| apps::class_of(*h) != "OrchardGenie") {
        if genie::is_on_top(h) {
            (last, ordinary) = (h, 0);
        } else {
            ordinary += 1;
        }
        // Windows itself has a few in front of everything that do not say that they are on top.
        if ordinary > 40 {
            break;
        }
    }
    last
}

/// A display, all of it and the part that the menu bar and the Dock leave free.
#[derive(Clone, Copy, PartialEq)]
struct Display {
    /// What Windows calls it.
    id: isize,
    whole: RECT,
    room: RECT,
    k: f32,
}

impl Display {
    fn at(spot: (i32, i32)) -> Display {
        unsafe {
            let m = MonitorFromPoint(POINT { x: spot.0, y: spot.1 }, MONITOR_DEFAULTTOPRIMARY);
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(m, &mut i);
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            Display { id: m.0 as isize, whole: i.rcMonitor, room: i.rcWork, k: (x as f32 / 96.0).max(0.5) }
        }
    }

    /// Where the points begin: at the edge at which the strip is. A Dock may stand there.
    fn corner(&self) -> (i32, i32) {
        (self.room.left, self.whole.top)
    }

    fn points(&self, r: RECT) -> Rect {
        let at = |v: i32, from: i32| (v - from) as f32 / self.k;
        Rect::new(at(r.left, self.corner().0), at(r.top, self.whole.top), (r.right - r.left) as f32 / self.k, (r.bottom - r.top) as f32 / self.k)
    }

    fn pixels(&self, r: Rect) -> RECT {
        let at = |v: f32, from: i32| (v * self.k).round() as i32 + from;
        let (left, top) = (at(r.x, self.corner().0), at(r.y, self.corner().1));
        RECT { left, top, right: left + (r.w * self.k).round() as i32, bottom: top + (r.h * self.k).round() as i32 }
    }

    fn area(&self) -> Rect {
        self.points(self.room)
    }

    fn horizon(&self) -> f32 {
        (self.whole.bottom - self.whole.top) as f32 / self.k * 0.5
    }

    fn pointer(&self) -> (f32, f32) {
        let (x, y) = cursor();
        self.point(x, y)
    }

    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.corner().0) as f32 / self.k, (y - self.corner().1) as f32 / self.k)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Real {
    /// On the display, with nothing of ours over it.
    There,
    /// It is to go. Since when, and since when it has been told.
    Leaves(Instant, Option<Instant>),
    /// Minimized by us.
    Away,
    /// It has been told to come back, and is back since then.
    Returns(Instant, Option<Instant>),
}

/// A window and what is seen instead of it.
struct Sheet {
    id: isize,
    /// Where it is or will be, as far as it can be seen, and how much larger it is than that at each edge.
    frame: RECT,
    border: [i32; 4],
    /// Where it comes back is for Windows to say: it fills the display, or the displays are others than when it went.
    loose: bool,
    look: warp::Look,
    real: Real,
    motion: Motion,
    goal: Pose,
    way: Way,
    rank: f32,
    hidden: bool,
    /// The picture for the strip, and the one that is as large as the window, with the time when that was taken.
    small: Option<Picture>,
    full: Option<(Picture, Instant)>,
    /// It is drawn over all windows and not in the strip.
    air: bool,
    /// Its picture may lie over its window, and does so since then.
    covers: bool,
    drawn: Option<Instant>,
    /// How much of the light of the pointer it has taken with it.
    glow: f32,
    /// How much of its shadow there is, and how solid all of it is.
    shadow: f32,
    solid: f32,
}

impl Sheet {
    fn new(id: isize, d: &Display) -> Option<Sheet> {
        let frame = genie::frame_of(id)?;
        let pose = Pose::flat(d.points(frame));
        Some(Sheet { id, frame, border: border_of(id, frame), loose: false, look: genie::look_of(id), real: Real::There, motion: Motion::at(pose), goal: pose, way: ui::ALONG, rank: 0.0, hidden: false, small: None, full: None, air: false, covers: false, drawn: None, glow: 0.0, shadow: 1.0, solid: 1.0 })
    }

    fn picture(&self) -> Option<&Picture> {
        self.full.as_ref().map(|f| &f.0).or(self.small.as_ref())
    }

    /// Brings the window back without a movement of Windows' own. If something else has done that already it is left as it is:
    /// asked once more a maximized one would get smaller.
    fn restore(&self, to_the_front: bool) {
        if !is_iconic(self.id) && !matches!(self.real, Real::Leaves(..)) {
            return;
        }
        genie::let_windows_animate(self.id, false);
        unsafe {
            let _ = ShowWindowAsync(hwnd(self.id), if to_the_front { SW_RESTORE } else { SW_SHOWNOACTIVATE });
            if to_the_front {
                let _ = SetForegroundWindow(hwnd(self.id));
            }
        }
    }

    /// Whether it rests in the strip, or moves only there.
    fn is_down(&self) -> bool {
        self.real == Real::Away && !self.air
    }

    fn size(&self) -> (f32, f32) {
        ((self.frame.right - self.frame.left).max(1) as f32, (self.frame.bottom - self.frame.top).max(1) as f32)
    }
}

fn border_of(id: isize, frame: RECT) -> [i32; 4] {
    whole_of(id).map_or([0; 4], |w| [frame.left - w.left, frame.top - w.top, w.right - frame.right, w.bottom - frame.bottom])
}

/// Where the strip is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Behind all windows.
    Ground,
    /// A window needs the room.
    Gone,
    /// The pointer has called it in front of that window.
    Over,
}

/// A sheet that is dragged.
struct Hand {
    id: isize,
    carried: Carried,
    /// It was taken from the stage, where its window was in this place.
    from: Option<RECT>,
}

/// A window that its program drags: where it was, and what was seen of it.
struct Pull {
    id: isize,
    whole: RECT,
    frame: RECT,
}

/// Windows of a test: these and no others are looked after, and nothing can be seen of all of it.
struct Trial(Vec<(isize, String)>);

struct Keeper {
    card: Card,
    tilter: Tilter,
    beat: beat::Beat,
    /// When the last picture was drawn, unless nothing has moved since.
    last: Option<Instant>,
    spot: (i32, i32),
    display: Display,
    groups: Groups,
    sheets: Vec<Sheet>,
    stacks: Vec<Stack>,
    lights: HashMap<u32, Light>,
    /// How long ago a stack set off for the strip, in seconds, as long as it is on its way.
    fresh: HashMap<u32, f32>,
    air: Surface,
    is_air_shown: bool,
    ground: Surface,
    is_ground_shown: bool,
    /// Says when Windows has taken the last pictures.
    given: Vec<HANDLE>,
    /// The strip has to be drawn again.
    dirty: bool,
    mask: Layer,
    masked: Option<(Vec<Stack>, Place)>,
    edge: Layer,
    is_edge_shown: bool,
    /// It has the keyboard while no window of the user can have it.
    focus: HWND,
    place: Place,
    /// The strip lies over a window as it does there, not turned.
    flat: bool,
    called: bool,
    looks: Looks,
    icons: HashMap<String, Option<Picture>>,
    blank: Picture,
    hooks: Vec<HWINEVENTHOOK>,
    /// Follows the windows of the program in front.
    follows: Option<(HWINEVENTHOOK, u32)>,
    /// The programs of the windows that may be put away.
    known: HashMap<isize, String>,
    /// Windows that have opened without coming to the front, and when.
    newcomers: Vec<(isize, Instant)>,
    shots: Receiver<(isize, Result<Shot>)>,
    send_shot: Sender<(isize, Result<Shot>)>,
    wanted: Vec<isize>,
    shooting: Vec<(isize, Instant)>,
    scan_at: Option<Instant>,
    tidy_at: Option<Instant>,
    /// The pointer is on the strip or was a moment ago.
    follows_pointer: bool,
    hover: Option<u32>,
    press: Option<(u32, isize, (f32, f32))>,
    hand: Option<Hand>,
    pull: Option<Pull>,
    /// The button went down on the desktop there.
    desk: Option<((i32, i32), Instant)>,
    at_edge: Option<Instant>,
    /// Windows that do not let themselves be minimized.
    stubborn: Vec<isize>,
    /// Those that may still do so because they were told to, and when they were given up.
    late: Vec<(isize, Instant)>,
    begins: bool,
    leaving: bool,
    trial: Option<Trial>,
}

impl Drop for Keeper {
    fn drop(&mut self) {
        unsafe {
            for h in self.hooks.iter().chain(self.follows.iter().map(|f| &f.0)) {
                let _ = UnhookWinEvent(*h);
            }
            let _ = DestroyWindow(self.focus);
        }
    }
}

impl Keeper {
    fn new(spot: (i32, i32), looks: Looks, trial: Option<Trial>) -> Result<Keeper> {
        let card = Card::new()?;
        let tilter = Tilter::new(&card.painter)?;
        let instance = unsafe { GetModuleHandleW(None)? };
        unsafe {
            // The thread that lets windows fly into the Dock may not be there.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(genie::proc), hInstance: instance.into(), lpszClassName: genie::CLASS, ..Default::default() });
        }
        let display = Display::at(spot);
        let (air, ground) = surfaces(&card, &display)?;
        let mask = Layer::among_others(w!("Orchard Stage"))?;
        let edge = Layer::new(w!("Orchard Stage Edge"))?;
        let focus = unsafe {
            let ex = WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT;
            let h = CreateWindowExW(ex, genie::CLASS, w!("Orchard Stage Focus"), WS_POPUP, display.whole.left, display.whole.top, 1, 1, None, None, Some(instance.into()), None)?;
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            h
        };
        if trial.is_some() {
            let on = BOOL(1);
            for h in [air.window, ground.window, mask.hwnd, edge.hwnd, focus] {
                unsafe { DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast(), 4)? };
            }
        }
        let blank = card.painter.shrinkable(4, 4, &[[236, 236, 236, 255]; 16])?;
        let hooks = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        // Orchard's own finder has windows too.
        .map(|(a, b)| unsafe { SetWinEventHook(a, b, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT) });
        let (send_shot, shots) = channel();
        let mut k = Keeper {
            card,
            tilter,
            beat: beat::Beat::new(),
            last: None,
            spot,
            display,
            groups: Groups::default(),
            sheets: Vec::new(),
            stacks: Vec::new(),
            lights: HashMap::new(),
            fresh: HashMap::new(),
            air,
            is_air_shown: false,
            ground,
            is_ground_shown: false,
            given: Vec::new(),
            dirty: true,
            mask,
            masked: None,
            edge,
            is_edge_shown: false,
            focus,
            place: Place::Gone,
            flat: false,
            called: false,
            looks,
            icons: HashMap::new(),
            blank,
            hooks: hooks.into(),
            follows: None,
            known: HashMap::new(),
            newcomers: Vec::new(),
            shots,
            send_shot,
            wanted: Vec::new(),
            shooting: Vec::new(),
            scan_at: None,
            tidy_at: None,
            follows_pointer: false,
            hover: None,
            press: None,
            hand: None,
            pull: None,
            desk: None,
            at_edge: None,
            stubborn: Vec::new(),
            late: Vec::new(),
            begins: true,
            leaving: false,
            trial,
        };
        let all = k.windows_here();
        k.groups = Groups::begin(&all);
        // The one in front may be on another display: then that one is the first here.
        k.add_sheets(&all);
        k.follow_program(unsafe { GetForegroundWindow() });
        k.arrange();
        Ok(k)
    }

    // ---- which windows there are

    /// The windows it looks after, the one in front first.
    fn windows_here(&mut self) -> Vec<(isize, String)> {
        let ours = |s: &Self, id: isize| s.sheets.iter().find(|s| s.id == id).is_some_and(|s| s.real != Real::There);
        if let Some(t) = &self.trial {
            return t.0.iter().filter(|t| unsafe { IsWindow(Some(hwnd(t.0))) }.as_bool() && (ours(self, t.0) || !is_iconic(t.0))).cloned().collect();
        }
        let mut all = Vec::new();
        for w in apps::stacked(false) {
            let id = w.hwnd;
            // The two of Split View have a display of their own, as full screen has.
            if super::split::is_half(id) {
                continue;
            }
            // One that we have minimized stays, whatever is known of it. One that the user has minimized is none of ours.
            let there = !w.minimized && !genie::is_on_top(hwnd(id)) && super::displays::display_of(id) == self.display.id;
            // What fills the display is left alone, and a game also when it was an ordinary window before.
            let full = || full::is_stage(id) && !(self.sheets.iter().any(|s| s.id == id) && full::may_be_left(self.display.id));
            if !ours(self, id) && (!there || self.stubborn.contains(&id) || full()) {
                continue;
            }
            // What a window can do may change right after it was made, but not the program it belongs to.
            if let Some(program) = self.known.get(&id).cloned().or_else(|| program_of(id)) {
                self.known.insert(id, program.clone());
                all.push((id, program));
            }
        }
        // What is on another desktop now is not seen, but it still belongs to us.
        let elsewhere = self.sheets.iter().filter(|s| s.real != Real::There && !all.iter().any(|a| a.0 == s.id)).filter_map(|s| {
            let there = unsafe { IsWindow(Some(hwnd(s.id))).as_bool() && IsWindowVisible(hwnd(s.id)).as_bool() } && is_cloaked(s.id);
            Some((s.id, self.groups.program(s.id).filter(|_| there)?.to_string()))
        });
        let elsewhere: Vec<(isize, String)> = elsewhere.collect();
        all.extend(elsewhere);
        self.known.retain(|id, _| unsafe { IsWindow(Some(hwnd(*id))) }.as_bool());
        all
    }

    fn add_sheets(&mut self, all: &[(isize, String)]) {
        for (id, _) in all {
            if self.sheet(*id).is_none() {
                match Sheet::new(*id, &self.display) {
                    Some(s) => self.sheets.push(s),
                    None => self.groups.forget(*id),
                }
            }
        }
    }

    fn sheet(&mut self, id: isize) -> Option<&mut Sheet> {
        self.sheets.iter_mut().find(|s| s.id == id)
    }

    /// Looks at all windows again.
    fn scan(&mut self) {
        if self.pull.is_some() {
            // The strip waits for a window that is being dragged, wherever that is.
            return self.scan_in(CALM);
        }
        self.look_after_late();
        let all = self.windows_here();
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        self.newcomers.extend(all.iter().filter(|a| a.0 != front && self.groups.program(a.0).is_none()).map(|a| (a.0, Instant::now())));
        let mut changed = self.groups.look(&all, front);
        // Something else has brought one back: another program, or that of the window itself.
        let woken: Vec<isize> = self.sheets.iter().filter(|s| s.is_down() && !is_iconic(s.id) && self.groups.program(s.id).is_some()).map(|s| s.id).collect();
        self.sheets.retain(|s| self.groups.program(s.id).is_some());
        kept().retain(|id| self.sheets.iter().any(|s| s.id == *id));
        self.add_sheets(&all);
        for s in self.sheets.iter_mut().filter(|s| s.real == Real::There) {
            if let Some(f) = genie::frame_of(s.id).filter(|f| *f != s.frame) {
                (s.frame, s.look, changed) = (f, genie::look_of(s.id), true);
                s.border = border_of(s.id, f);
            }
        }
        woken.into_iter().for_each(|id| self.wake(id));
        if changed {
            self.arrange();
        }
    }

    /// A program that was busy has minimized its window after all, and nobody knows of that any more: it comes back.
    fn look_after_late(&mut self) {
        self.late.retain(|(id, since)| {
            let gone = is_iconic(*id);
            if gone {
                let _ = unsafe { ShowWindowAsync(hwnd(*id), SW_SHOWNOACTIVATE) };
            }
            !gone && since.elapsed() < VERY_LATE
        });
    }

    fn scan_in(&mut self, wait: Duration) {
        self.scan_at = Some(Instant::now() + wait);
    }

    fn on(&mut self, event: u32, id: isize) {
        let is_ours = |s: &mut Self| s.sheet(id).is_some();
        match event {
            EVENT_SYSTEM_FOREGROUND => self.comes_forward(id),
            EVENT_SYSTEM_MOVESIZESTART => self.is_pulled(id),
            EVENT_SYSTEM_MOVESIZEEND => {
                self.pull = None;
                self.scan_in(SOON);
            }
            EVENT_OBJECT_LOCATIONCHANGE if is_ours(self) => self.scan_in(CALM),
            EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE if !is_ours(self) => {}
            // Menus and the like.
            EVENT_OBJECT_SHOW if !can_be_minimized(hwnd(id)) => {}
            EVENT_OBJECT_LOCATIONCHANGE => {}
            _ => self.scan_in(SOON),
        }
    }

    fn comes_forward(&mut self, id: isize) {
        let h = hwnd(id);
        if h == self.focus || self.trial.is_some() {
            return;
        }
        self.follow_program(h);
        if super::split::is_half(id) {
            return self.scan_in(SOON);
        }
        if full::is_desktop(&apps::class_of(h)) {
            // The last window may just have been closed: only a click means the desktop itself.
            if is_held() && is_desktop_at(cursor()) {
                self.desk = Some((cursor(), Instant::now()));
            }
            return;
        }
        // A question belongs to its window, which does not come with it when it is minimized.
        let owner = unsafe { GetAncestor(h, GA_ROOTOWNER) }.0 as isize;
        let asks = self.sheet(id).is_none();
        let id = if asks { owner } else { id };
        match self.sheet(id).map(|s| s.real) {
            Some(Real::There) => {
                self.newcomers.retain(|n| n.1.elapsed() < LATE);
                if self.newcomers.iter().any(|n| n.0 == id) && self.groups.part(id) {
                    self.arrange();
                } else {
                    self.groups.show(id);
                }
            }
            Some(Real::Away) if asks => self.show(id),
            Some(Real::Away) => self.wake(id),
            // Windows itself looks for the next one while others go.
            Some(_) => {}
            None => self.scan_in(SOON),
        }
    }

    /// Its windows tell when they move. All windows would tell far too much.
    fn follow_program(&mut self, h: HWND) {
        let mut program = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut program)) };
        if program != self.follows.map_or(0, |f| f.1) {
            unsafe {
                if let Some((hook, _)) = self.follows.take() {
                    let _ = UnhookWinEvent(hook);
                }
                let hook = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(heard), program, 0, WINEVENT_OUTOFCONTEXT);
                self.follows = (program != 0 && !hook.is_invalid()).then_some((hook, program));
            }
        }
    }

    // ---- who goes where

    /// Whether a window belongs on the stage now.
    fn is_out(&self, id: isize) -> bool {
        self.leaving || self.groups.is_on_stage(id) && self.hand.as_ref().is_none_or(|h| h.id != id)
    }

    /// The light on the stack that a sheet belongs to.
    fn light_on(&self, id: isize) -> f32 {
        let stack = self.stacks.iter().find(|s| s.sheets.iter().any(|s| s.id == id));
        stack.and_then(|s| self.lights.get(&s.group)).map_or(0.0, Light::value)
    }

    /// The strip without the sheet in the hand.
    fn lay_out(&self, flat: bool) -> Vec<Stack> {
        let hand = self.hand.as_ref().map(|h| h.id);
        let member = |id: &isize| {
            let s = self.sheets.iter().find(|s| s.id == *id && Some(*id) != hand)?;
            let r = self.display.points(s.frame);
            Some(Member { id: *id, program: self.groups.program(*id)?, size: (r.w, r.h) })
        };
        let groups: Vec<(&Group, Vec<Member>)> = self.groups.strip().iter().filter(|_| !self.leaving).map(|g| (g, g.windows.iter().filter_map(member).collect())).collect();
        ui::lay_out(&groups, self.display.area(), flat)
    }

    /// Brings everything in line with who is on the stage and how much room there is.
    fn arrange(&mut self) {
        let (d, now) = (self.display, Instant::now());
        let hand = self.hand.as_ref().map(|h| h.id);
        let stacks = self.lay_out(false);
        let there = self.sheets.iter().filter(|s| self.is_out(s.id)).map(|s| d.points(s.frame));
        let room = ui::has_room(there, &stacks, d.horizon());
        let before = self.place;
        self.called &= !room && !stacks.is_empty();
        self.place = match (room, self.called) {
            (true, _) => Place::Ground,
            (_, true) => Place::Over,
            _ => Place::Gone,
        };
        if self.place != Place::Gone {
            self.flat = self.place == Place::Over;
        }
        let stacks = if self.flat { self.lay_out(true) } else { stacks };
        // What the pointer has lit takes its light with it.
        let glow: Vec<f32> = self.sheets.iter().map(|s| self.light_on(s.id)).collect();
        for s in stacks.iter().filter(|s| !self.stacks.iter().any(|o| o.group == s.group)) {
            self.fresh.insert(s.group, 0.0);
        }
        self.stacks = stacks;
        self.fresh.retain(|g, _| self.stacks.iter().any(|s| s.group == *g));
        self.lights.retain(|g, _| self.stacks.iter().any(|s| s.group == *g));
        self.hover = self.hover.filter(|h| self.stacks.iter().any(|s| s.group == *h));
        let nowhere = ui::away(Pose { cx: 90.0, mid: d.area().cy(), high: 95.0, wide: 150.0, tilt: 1.0 });
        let mut wanted = Vec::new();
        for (i, glow) in glow.into_iter().enumerate() {
            let id = self.sheets[i].id;
            if Some(id) == hand {
                continue;
            }
            let out = self.is_out(id);
            let place = self.stacks.iter().flat_map(|s| &s.sheets).find(|s| s.id == id).cloned();
            let s = &mut self.sheets[i];
            if out {
                (s.goal, s.way) = (Pose::flat(d.points(s.frame)), ui::OUT);
            } else {
                let pose = place.as_ref().map_or(nowhere, |p| p.pose);
                (s.rank, s.hidden) = place.as_ref().map_or((0.0, true), |p| (p.rank, p.hidden));
                s.goal = if self.place == Place::Gone && place.is_some() { ui::away(pose) } else { pose };
                s.way = if s.air { ui::IN } else { ui::ALONG };
                if before == Place::Gone && self.place != Place::Gone && s.is_down() {
                    // It comes from beyond the edge as it will stand there.
                    s.motion = Motion::at(ui::away(pose));
                }
            }
            match (s.real, out) {
                (Real::There, true) => s.motion = Motion::at(s.goal),
                (Real::There, false) => {
                    s.real = Real::Leaves(now, None);
                    s.motion = Motion::at(Pose::flat(d.points(s.frame)));
                    (s.way, s.air, s.covers, s.drawn, s.glow, s.shadow, s.solid) = (ui::IN, true, false, None, 0.0, 0.0, 1.0);
                    if s.full.as_ref().is_none_or(|f| f.1.elapsed() > FRESH) {
                        s.full = None;
                        wanted.push(id);
                    }
                }
                (Real::Leaves(_, None), true) => (s.real, s.air) = (Real::There, false),
                (Real::Away, true) => {
                    if !s.air {
                        s.glow = glow;
                        s.motion = Motion::at(s.motion.pose().lifted(s.glow));
                        (s.air, s.shadow, s.solid) = (true, 1.0, 1.0);
                    }
                    if s.full.is_none() {
                        wanted.push(id);
                    }
                }
                (Real::Returns(_, Some(_)), false) => {
                    // Its photograph is still there, unless it has come without one.
                    let covers = s.air && s.full.is_some();
                    (s.real, s.solid, s.air, s.covers) = (Real::Leaves(now, None), 1.0, true, covers);
                    if !covers {
                        s.drawn = None;
                        wanted.push(id);
                    }
                }
                _ => {}
            }
        }
        wanted.into_iter().for_each(|id| self.shoot(id));
        self.dirty = true;
        self.show_mask();
        self.level_air();
    }

    /// The first window of a stack was clicked, or asked for by the Dock.
    fn show(&mut self, id: isize) {
        self.called = false;
        if self.groups.show(id) {
            self.arrange();
        } else if self.sheet(id).is_none_or(|s| s.real == Real::There) {
            // It has come out of the strip since it was asked for.
            super::actions::activate(&[id]);
        }
    }

    /// A window has come back without us: it is there already, and the others of its group come without a flight.
    fn wake(&mut self, id: isize) {
        self.called = false;
        self.groups.show(id);
        let now = Instant::now();
        for i in 0..self.sheets.len() {
            let s = &mut self.sheets[i];
            if self.groups.is_on_stage(s.id) && matches!(s.real, Real::Away) {
                s.air = false;
                s.motion = Motion::at(Pose::flat(self.display.points(s.frame)));
                s.real = Real::Returns(now, None);
                if s.id != id {
                    s.restore(false);
                }
            }
        }
        self.arrange();
    }

    // ---- minimizing and restoring

    fn put_away(&mut self, i: usize) {
        let id = self.sheets[i].id;
        kept().push(id);
        self.sheets[i].loose = unsafe { IsZoomed(hwnd(id)) }.as_bool();
        genie::let_windows_animate(id, false);
        if unsafe { GetForegroundWindow() } == hwnd(id) {
            // Else Windows would look for the next one by itself, and the menu bar would show that for a moment.
            let next = self.groups.stage().iter().find(|w| self.sheets.iter().any(|s| s.id == **w && s.real == Real::There));
            let _ = unsafe { SetForegroundWindow(next.map_or(self.focus, |w| hwnd(*w))) };
        }
        let _ = unsafe { ShowWindowAsync(hwnd(id), SW_SHOWMINNOACTIVE) };
        self.sheets[i].real = Real::Leaves(Instant::now(), Some(Instant::now()));
    }

    /// Everybody is in place: the windows themselves come, the last one first.
    fn land(&mut self) {
        let mut order: Vec<isize> = self.groups.stage().to_vec();
        if self.leaving {
            let mut rest: Vec<&Group> = self.groups.strip().iter().collect();
            rest.sort_by_key(|g| std::cmp::Reverse(g.used));
            order.extend(rest.iter().flat_map(|g| &g.windows));
        }
        let now = Instant::now();
        // Whoever has gone somewhere else meanwhile stays there.
        let front = unsafe { GetForegroundWindow() };
        let waits = front.is_invalid() || front == self.focus || full::is_desktop(&apps::class_of(front)) || self.sheets.iter().any(|s| hwnd(s.id) == front);
        let first = order.first().copied().filter(|_| waits && !self.leaving && self.trial.is_none());
        for id in order.iter().rev() {
            if let Some(s) = self.sheets.iter_mut().find(|s| s.id == *id && s.real == Real::Away) {
                s.real = Real::Returns(now, None);
                s.restore(Some(*id) == first);
            }
        }
    }

    /// One behind the other, as they are in their group.
    fn put_in_order(&self) {
        // One that Windows had docked at the side of the display comes back to where it was before that.
        for s in self.sheets.iter().filter(|s| !s.loose && matches!(s.real, Real::Returns(_, Some(_))) && !is_iconic(s.id)) {
            if genie::frame_of(s.id).is_some_and(|f| f != s.frame) {
                let b = s.border;
                let (x, y) = (s.frame.left - b[0], s.frame.top - b[1]);
                let (w, h) = (s.frame.right + b[2] - x, s.frame.bottom + b[3] - y);
                let _ = unsafe { SetWindowPos(hwnd(s.id), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
            }
        }
        let there = |id: &&isize| self.sheets.iter().any(|s| s.id == **id && matches!(s.real, Real::There | Real::Returns(_, Some(_))));
        let mut order: Vec<isize> = self.groups.stage().iter().filter(there).copied().collect();
        if self.leaving {
            let mut rest: Vec<&Group> = self.groups.strip().iter().collect();
            rest.sort_by_key(|g| std::cmp::Reverse(g.used));
            order.extend(rest.iter().flat_map(|g| &g.windows).filter(there));
        }
        for w in order.windows(2) {
            let _ = unsafe { SetWindowPos(hwnd(w[1]), Some(hwnd(w[0])), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
        }
    }

    /// Moves the windows themselves on. Returns whether one of them is waited for.
    fn advance(&mut self) -> bool {
        let patience = if self.begins { PATIENCE_AT_FIRST } else { PATIENCE };
        // Those that go do so together.
        let goes = |s: &&mut Sheet| matches!(s.real, Real::Leaves(_, None));
        let ready = self.sheets.iter_mut().filter(goes).all(|s| s.full.is_some() || matches!(s.real, Real::Leaves(since, _) if since.elapsed() > patience));
        let mut any = false;
        for s in self.sheets.iter_mut().filter(goes).filter(|_| ready) {
            s.full.get_or_insert_with(|| (self.blank.clone(), Instant::now() - FRESH));
            (s.covers, any) = (true, true);
        }
        if ready {
            self.begins = false;
        }
        for i in 0..self.sheets.len() {
            if self.sheets[i].drawn.is_some_and(|t| t.elapsed() >= SHOWN) && matches!(self.sheets[i].real, Real::Leaves(_, None)) {
                self.put_away(i);
            }
        }
        // The windows on the stage come together too.
        let hand = self.hand.as_ref().map(|h| h.id);
        let horizon = self.display.horizon();
        let mut coming = self.sheets.iter().filter(|s| s.real == Real::Away && Some(s.id) != hand && self.is_out(s.id)).peekable();
        if coming.peek().is_some() && coming.all(|s| s.motion.left_to_go(&s.goal, horizon) < LAND) {
            self.land();
        }
        let (mut lost, mut back) = (Vec::new(), false);
        for s in &mut self.sheets {
            match s.real {
                Real::Leaves(_, Some(told)) if is_iconic(s.id) => {
                    genie::let_windows_animate(s.id, true);
                    s.real = Real::Away;
                    trace::note("stage: until a window is away", told);
                }
                Real::Leaves(_, Some(told)) if told.elapsed() > TOO_LATE => lost.push(s.id),
                Real::Returns(told, None) if !is_iconic(s.id) || told.elapsed() > TOO_LATE => {
                    s.real = Real::Returns(told, Some(Instant::now()));
                    s.shadow = 0.0;
                    kept().retain(|id| *id != s.id);
                    back = true;
                    trace::note("stage: until a window is back", told);
                }
                Real::Returns(_, Some(since)) => {
                    let settle = if is_held() || !s.air { 0.0 } else if genie::is_tinted(hwnd(s.id)) { COLOUR } else { SETTLE };
                    // The user, or its program, has other plans with it.
                    let moved = genie::frame_of(s.id).is_some_and(|f| f.left.abs_diff(s.frame.left) + f.top.abs_diff(s.frame.top) > 12);
                    s.solid = (1.0 - (since.elapsed().as_secs_f32() - settle) / MELT).clamp(0.0, 1.0);
                    if s.solid == 0.0 || moved || !s.air {
                        genie::let_windows_animate(s.id, true);
                        (s.real, s.air, s.full, s.solid) = (Real::There, false, None, 1.0);
                        self.scan_at.get_or_insert(Instant::now() + CALM);
                    }
                }
                _ => {}
            }
            any |= !matches!(s.real, Real::There | Real::Away);
        }
        if back && !self.sheets.iter().any(|s| matches!(s.real, Real::Returns(_, None))) {
            self.put_in_order();
        }
        if back && self.sheets.iter().any(|s| matches!(s.real, Real::Returns(_, Some(_))) && !self.is_out(s.id)) {
            // While it was on its way back another group was chosen.
            self.arrange();
            any = true;
        }
        for id in lost.iter().copied() {
            // It wants to stay: then it is left alone from now on.
            genie::let_windows_animate(id, true);
            self.stubborn.push(id);
            self.late.push((id, Instant::now()));
            self.groups.forget(id);
            self.sheets.retain(|s| s.id != id);
            kept().retain(|k| *k != id);
        }
        if !lost.is_empty() {
            self.arrange();
        }
        any
    }

    /// Switched off: every window goes back to its place.
    fn leave(&mut self) {
        if !self.leaving {
            (self.leaving, self.called, self.press, self.pull, self.desk) = (true, false, None, None, None);
            self.hand = None;
            self.arrange();
        }
    }

    /// Switched on again before that was over.
    fn stay(&mut self) {
        if std::mem::replace(&mut self.leaving, false) {
            self.arrange();
        }
    }

    fn is_over(&self) -> bool {
        self.leaving && self.sheets.iter().all(|s| s.real == Real::There)
    }

    /// Orchard ends: everything is as it was, at once.
    fn end(&mut self) {
        self.leaving = true;
        let mut mine = Vec::new();
        for s in &mut self.sheets {
            if matches!(s.real, Real::Away | Real::Leaves(_, Some(_))) {
                s.restore(false);
            }
            // The others of these have been told already.
            if matches!(s.real, Real::Away | Real::Leaves(_, Some(_)) | Real::Returns(_, None)) {
                mine.push(s.id);
            }
            s.real = Real::There;
        }
        let began = Instant::now();
        while mine.iter().any(|id| is_iconic(*id)) && began.elapsed() < Duration::from_millis(400) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.put_in_order();
        for id in &mine {
            genie::let_windows_animate(*id, true);
        }
        kept().clear();
    }

    // ---- photographs

    fn shoot(&mut self, id: isize) {
        if !self.wanted.contains(&id) && !self.shooting.iter().any(|s| s.0 == id) {
            self.wanted.push(id);
        }
        self.load_cameras();
    }

    fn load_cameras(&mut self) {
        self.shooting.retain(|s| s.1.elapsed() < TOO_LATE);
        while self.shooting.len() < CAMERAS && !self.wanted.is_empty() {
            let id = self.wanted.remove(0);
            self.shooting.push((id, Instant::now()));
            let (send, thread, device) = (self.send_shot.clone(), unsafe { GetCurrentThreadId() }, self.card.painter.device.clone());
            std::thread::spawn(move || {
                unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let _ = send.send((id, genie::portrait(&device, id)));
                genie::wake(thread);
            });
        }
    }

    fn develop(&mut self, id: isize, shot: Result<Shot>) {
        if let Some((_, began)) = self.shooting.iter().find(|s| s.0 == id) {
            trace::note("stage: photograph", *began);
        }
        self.shooting.retain(|s| s.0 != id);
        // Orchard's own buttons lie on the window and are on no photograph of it.
        let picture = shot.and_then(|s| corner::with_stamp(id, |stamp| self.card.painter.finish(&s.texture, &s.part, stamp))).ok();
        if let Some(p) = picture {
            self.keep_picture(id, p);
        }
        self.load_cameras();
    }

    fn keep_picture(&mut self, id: isize, p: Picture) {
        if let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) {
            s.full = Some((p, Instant::now()));
            self.dirty |= s.is_down();
            if s.real == Real::There || s.is_down() {
                // It is as large as the window, and maybe nobody needs it.
                self.tidy_at.get_or_insert(Instant::now() + LINGER);
            }
        }
    }

    /// The pointer comes: what will be needed when it clicks is made ready.
    fn foresee(&mut self) {
        let hover = self.hover;
        let ahead = |k: &Self, id: isize| k.stacks.iter().any(|s| Some(s.group) == hover && s.sheets.iter().any(|s| s.id == id));
        let all: Vec<isize> = self.sheets.iter().filter(|s| if s.real == Real::There { s.full.as_ref().is_none_or(|f| f.1.elapsed() > FRESH / 2) } else { s.is_down() && s.full.is_none() && ahead(self, s.id) }).map(|s| s.id).collect();
        all.into_iter().for_each(|id| self.shoot(id));
    }

    /// Large pictures that nobody needs any more.
    fn tidy(&mut self) {
        for s in self.sheets.iter_mut().filter(|s| s.real == Real::There || s.is_down()) {
            if s.real == Real::There || s.small.is_some() {
                s.full = None;
            }
        }
        self.dirty = true;
    }

    fn dress(&mut self, looks: Looks) {
        self.looks = looks;
        self.icons.clear();
        self.dirty = true;
    }

    fn icon(&mut self, program: &str) -> Option<Picture> {
        if let Some(i) = self.icons.get(program) {
            return i.clone();
        }
        let bitmap = self.looks.get(program).and_then(|l| l.icon.clone());
        let picture = bitmap.and_then(|b| {
            let l = b.full();
            self.card.painter.shrinkable(l.w as i32, l.h as i32, &l.px).ok()
        });
        self.icons.insert(program.to_string(), picture.clone());
        picture
    }

    // ---- the mouse

    fn mouse(&mut self, e: Event) {
        let Event::Mouse(window, input, x, y) = e else { return };
        let at = self.display.point(x, y);
        if window == self.edge.id() {
            self.at_edge.get_or_insert_with(Instant::now);
        } else if window == self.mask.id() {
            if !std::mem::replace(&mut self.follows_pointer, true) {
                self.hover = self.stack_at(at).map(|s| s.0);
                self.foresee();
            }
            match input {
                Input::LeftDown if self.hand.is_none() && !self.leaving => self.press = self.stack_at(at).map(|(group, id)| (group, id, at)),
                Input::LeftUp if self.hand.is_none() => self.click(at),
                _ => {}
            }
        }
    }

    fn stack_at(&self, (x, y): (f32, f32)) -> Option<(u32, isize)> {
        self.stacks.iter().find_map(|s| Some((s.group, s.hit(x, y, self.display.horizon())?)))
    }

    fn click(&mut self, at: (f32, f32)) {
        let Some((group, ..)) = self.press.take() else { return };
        if self.stack_at(at).is_some_and(|s| s.0 == group) && self.groups.choose(group) {
            self.called = false;
            self.arrange();
        }
    }

    /// Looks where the pointer is as long as that matters. Returns after how many milliseconds to look again.
    fn follow_pointer(&mut self) -> u32 {
        let mut wait = INFINITE;
        let (x, y) = cursor();
        let at = self.display.pointer();
        if let Some(since) = self.at_edge {
            let there = (self.display.corner().0..self.display.corner().0 + 2).contains(&x);
            if !there || is_held() || self.place != Place::Gone {
                self.at_edge = None;
            } else if since.elapsed() >= DWELL {
                self.at_edge = None;
                (self.called, self.follows_pointer) = (true, true);
                self.arrange();
                self.foresee();
            } else {
                wait = NAP;
            }
        }
        if let Some((from, since)) = self.desk {
            if is_held() {
                wait = NAP;
            } else {
                self.desk = None;
                let near = x.abs_diff(from.0) + y.abs_diff(from.1) < 8;
                if near && since.elapsed() < Duration::from_secs(1) && is_desktop_at((x, y)) && self.groups.clear() {
                    self.arrange();
                }
            }
        }
        if let Some(p) = &self.pull {
            let (id, whole, frame) = (p.id, p.whole, p.frame);
            let now = whole_of(id).unwrap_or(whole);
            let same = (now.right - now.left, now.bottom - now.top) == (whole.right - whole.left, whole.bottom - whole.top);
            if !is_held() {
                self.pull = None;
            } else {
                wait = NAP;
                // A window that was in a place of its own gets its size back on the way: only an edge that is pulled counts.
                let moved = same && (now.left, now.top) != (whole.left, whole.top) || now.left != whole.left && now.right != whole.right;
                if moved && Carried::is_home(at) && at.0 >= 0.0 && self.place == Place::Ground && self.display.area().contains(at.0.max(0.0), at.1) {
                    self.pull = None;
                    self.take_out(id, frame, at);
                }
            }
        }
        if let Some((_, id, from)) = self.press.filter(|_| self.hand.is_none()) {
            if is_held() && (at.0 - from.0).hypot(at.1 - from.1) > START {
                self.lift(id, from);
            } else if !is_held() {
                // It was let go, and nobody has said so: then it was not here.
                self.press = None;
            }
        }
        if self.hand.is_some() {
            if held(VK_ESCAPE) || !is_held() {
                self.let_go(at, held(VK_ESCAPE));
            }
            return 0;
        }
        if self.follows_pointer {
            let on = unsafe { WindowFromPoint(POINT { x, y }) } == self.mask.hwnd;
            let hover = self.stack_at(at).filter(|_| on && !self.leaving).map(|s| s.0);
            if hover != self.hover {
                self.hover = hover;
                self.foresee();
            }
            let over = self.place == Place::Over;
            if over && (at.0 > ui::WIDTH || at.0 < 0.0 || !self.display.area().contains(at.0, at.1)) && self.press.is_none() {
                self.called = false;
                self.arrange();
            }
            self.follows_pointer = on || self.place == Place::Over || self.press.is_some();
            if !self.follows_pointer {
                (self.hover, self.tidy_at) = (None, Some(Instant::now() + LINGER));
            }
            wait = wait.min(NAP);
        }
        wait
    }

    /// Takes a sheet out of its stack.
    fn lift(&mut self, id: isize, from: (f32, f32)) {
        let lit = self.light_on(id);
        let (d, horizon) = (self.display, self.display.horizon());
        self.press = None;
        let Some(s) = self.sheet(id).filter(|s| s.real == Real::Away) else { return };
        let r = d.points(s.frame);
        s.motion = Motion::at(s.motion.pose().lifted(lit));
        (s.air, s.glow, s.shadow, s.solid) = (true, 1.0, 1.0, 1.0);
        let carried = Carried::new(s.motion.pose(), from, (r.w, r.h), horizon);
        self.hand = Some(Hand { id, carried, from: None });
        self.shoot(id);
        self.arrange();
    }

    fn is_pulled(&mut self, id: isize) {
        let sheet = self.sheets.iter().find(|s| s.id == id && s.real == Real::There).map(|s| s.frame);
        if let (Some(frame), Some(whole), false) = (sheet, whole_of(id), self.leaving) {
            self.pull = Some(Pull { id, whole, frame });
            self.shoot(id);
        }
    }

    /// A window that its program drags has come to the strip: from here on it goes with the pointer as a sheet.
    fn take_out(&mut self, id: isize, home: RECT, at: (f32, f32)) {
        let (d, now) = (self.display, Instant::now());
        snap::let_go(id);
        unsafe {
            let _ = SendNotifyMessageW(hwnd(id), WM_CANCELMODE, WPARAM(0), LPARAM(0));
            if super::finder::is_own(id) {
                let _ = PostMessageW(Some(hwnd(id)), WM_CAPTURECHANGED, WPARAM(0), LPARAM(0));
            }
        }
        let seen = genie::frame_of(id).unwrap_or(home);
        let Some(s) = self.sheet(id) else { return };
        let r = d.points(home);
        s.motion = Motion::at(Pose::flat(d.points(seen)));
        (s.real, s.air, s.covers, s.drawn, s.glow, s.shadow, s.solid) = (Real::Leaves(now, None), true, false, None, 1.0, 1.0, 1.0);
        let carried = Carried::new(s.motion.pose(), at, (r.w, r.h), d.horizon());
        self.hand = Some(Hand { id, carried, from: Some(home) });
        self.arrange();
    }

    /// The sheet in the hand is let go: it stays in the middle as a window, or goes into the strip.
    fn let_go(&mut self, at: (f32, f32), cancelled: bool) {
        let Some(h) = self.hand.take() else { return };
        self.follows_pointer = true;
        let d = self.display;
        if !cancelled && !Carried::is_home(at) {
            let place = d.pixels(h.carried.place(at, d.area()));
            if h.from.is_none() {
                self.groups.add(h.id);
            }
            self.move_to(h.id, place);
        } else {
            if let (Some(home), true) = (h.from, h.from.is_some()) {
                self.move_to(h.id, home);
            }
            if h.from.is_some() && !cancelled {
                self.groups.take_out(h.id);
            }
        }
        self.arrange();
    }

    /// Says where a window is to be when it is restored. One that filled the display does so again.
    fn move_to(&mut self, id: isize, to: RECT) {
        let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) else { return };
        let (h, b) = (hwnd(id), s.border);
        let all = RECT { left: to.left - b[0], top: to.top - b[1], right: to.right + b[2], bottom: to.bottom + b[3] };
        unsafe {
            if !is_iconic(id) && !matches!(s.real, Real::Leaves(_, Some(_))) {
                let _ = SetWindowPos(h, None, all.left, all.top, all.right - all.left, all.bottom - all.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
                s.frame = to;
                return;
            }
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(h, &mut p).is_err() || p.flags.contains(WPF_RESTORETOMAXIMIZED) {
                return;
            }
            // Windows counts from the corner of the part of the display that is free for windows.
            let (x, y) = (self.display.room.left - self.display.whole.left, self.display.room.top - self.display.whole.top);
            p.rcNormalPosition = RECT { left: all.left - x, top: all.top - y, right: all.right - x, bottom: all.bottom - y };
            (p.flags, p.showCmd) = (WPF_ASYNCWINDOWPLACEMENT, SW_SHOWMINNOACTIVE.0 as u32);
            if SetWindowPlacement(h, &p).is_ok() {
                s.frame = to;
            }
        }
    }

    // ---- what is seen

    /// Does what is due. Returns for how many milliseconds nothing else is.
    fn step(&mut self) -> u32 {
        for (event, id) in HEARD.take() {
            self.on(event, id);
        }
        for e in window::take_events() {
            self.mouse(e);
        }
        while let Ok((id, shot)) = self.shots.try_recv() {
            self.develop(id, shot);
        }
        let mut wait = INFINITE;
        let left = |at: Instant| at.saturating_duration_since(Instant::now()).as_millis() as u32;
        if let Some(at) = self.scan_at {
            if at > Instant::now() {
                wait = left(at) + 1;
            } else {
                self.scan_at = None;
                self.scan();
            }
        }
        if let Some(at) = self.tidy_at {
            if at > Instant::now() {
                wait = wait.min(left(at) + 1);
            } else {
                self.tidy_at = None;
                // While the pointer is on the strip it may click any moment, and it says when it leaves.
                if !self.follows_pointer {
                    self.tidy();
                }
            }
        }
        wait = wait.min(self.follow_pointer());
        let waits = self.advance();
        if self.animate() {
            return 0;
        }
        self.last = None;
        // A window that is told something is looked after until it has done that.
        if waits { wait.min(4) } else { wait }
    }

    /// Whether anything of ours has still a way to go.
    fn is_moving(&self) -> bool {
        let lit = |g: &u32, l: &Light| l.value() != if self.hover == Some(*g) { 1.0 } else { 0.0 };
        self.dirty || self.hand.is_some() || self.is_air_shown || self.hover.is_some_and(|h| !self.lights.contains_key(&h)) || self.lights.iter().any(|(g, l)| lit(g, l)) || self.sheets.iter().any(|s| s.air && (s.covers || s.real == Real::Away) || s.is_down() && s.motion.pose() != s.goal)
    }

    /// Moves everything on by one picture. Returns whether anything moves.
    fn animate(&mut self) -> bool {
        if !self.is_moving() {
            return false;
        }
        let dt = match self.last {
            Some(last) => {
                self.beat.wait();
                // Only for what was really drawn: nobody says anything about the other one, and Windows waits far longer
                // for that than it was told to.
                for ready in self.given.drain(..) {
                    unsafe { WaitForSingleObjectEx(ready, 2, false) };
                }
                // As in `genie`: a picture that comes a little later than the turn of the display is always in time for
                // the next one.
                std::thread::sleep(Duration::from_millis(2));
                trace::note("stage: between pictures", last);
                last.elapsed().as_secs_f32().clamp(0.001, 0.05)
            }
            None => 0.004,
        };
        self.last = Some(Instant::now());
        // Without animations everything is there at once.
        let dt = if genie::is_wanted() { dt } else { 10.0 };
        self.advance_poses(dt);
        let began = Instant::now();
        let drawn = self.draw_air().and_then(|_| self.draw_ground());
        trace::note("stage: drawing", began);
        if drawn.is_err() && unsafe { self.card.painter.device.GetDeviceRemovedReason() }.is_err() {
            // The driver has started anew, and everything that was on the graphics card is gone.
            self.start_over();
        }
        true
    }

    fn advance_poses(&mut self, dt: f32) {
        let at = self.display.pointer();
        let horizon = self.display.horizon();
        let hand = self.hand.as_mut().map(|h| {
            h.carried.step(at, dt);
            (h.id, h.carried.pose(at))
        });
        let stage: Vec<isize> = self.sheets.iter().filter(|s| self.is_out(s.id)).map(|s| s.id).collect();
        for s in &mut self.sheets {
            // Its own shadow goes with the window: ours takes its place.
            s.shadow = if matches!(s.real, Real::Returns(_, Some(_)) | Real::Leaves(_, None)) && hand.is_none_or(|h| h.0 != s.id) { 0.0 } else { (s.shadow + dt / 0.06).min(1.0) };
            if let Some((_, pose)) = hand.filter(|h| h.0 == s.id) {
                s.motion = Motion::at(pose);
                continue;
            }
            if matches!(s.real, Real::Away | Real::Returns(..)) {
                let moves = s.motion.step(&s.goal, &s.way, dt);
                if !s.air {
                    self.dirty |= moves;
                } else if s.real == Real::Away && !stage.contains(&s.id) && s.motion.left_to_go(&s.goal, horizon) < 0.4 {
                    // It has arrived in the strip, where a small picture is enough.
                    s.small = s.full.take().and_then(|f| self.card.painter.smaller(&f.0, SMALL).ok()).or(s.small.take());
                    (s.air, s.covers, s.drawn, s.way) = (false, false, None, ui::ALONG);
                    self.dirty = true;
                }
            }
        }
        for s in &self.stacks {
            self.dirty |= self.lights.entry(s.group).or_default().step(self.hover == Some(s.group) && self.hand.is_none(), dt);
        }
        let in_air = |id: isize| self.sheets.iter().any(|s| s.id == id && s.air);
        for (g, age) in &mut self.fresh {
            let flies = self.stacks.iter().any(|s| s.group == *g && s.sheets.iter().any(|s| in_air(s.id)));
            *age = if flies { *age + dt } else { 10.0 };
        }
    }

    /// How a sheet looks on a surface whose corner is there, in pixels of the display.
    fn drawn(&self, s: &Sheet, origin: (i32, i32)) -> Drawn {
        let k = self.display.k;
        let out = self.is_out(s.id) || self.hand.as_ref().is_some_and(|h| h.id == s.id);
        let light = if out { s.glow } else { self.light_on(s.id) };
        let pose = if out { s.motion.pose() } else { s.motion.pose().lifted(light) };
        let place = |q: Quad| {
            let corner = self.display.corner();
            let (x, y) = ((origin.0 - corner.0) as f32, (origin.1 - corner.1) as f32);
            Quad { left: q.left * k - x, right: q.right * k - x, near: (q.near.0 * k - y, q.near.1 * k - y), far: (q.far.0 * k - y, q.far.1 * k - y) }
        };
        let size = s.size();
        // 1 is as large as the window, and in the strip it is 0.
        let scale = pose.high * k / size.1;
        let large = ((scale - 0.2) / 0.8).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * large;
        let whole = s.frame.left <= self.display.whole.left && s.frame.right >= self.display.whole.right;
        let l = &s.look;
        let shadow = Shadow { strength: mix(0.24, if whole { 0.0 } else { l.strength }) * s.shadow * s.solid, reach: mix(9.0 * k, l.reach), drop: mix(3.0 * k, l.drop), grow: mix(0.0, l.grow) };
        let shade = ui::shade(s.rank * (1.0 - large), pose.tilt, light);
        Drawn {
            quad: place(pose.quad(self.display.horizon())),
            horizon: self.display.horizon() * k - (origin.1 - self.display.whole.top) as f32,
            size,
            radius: mix(ui::CORNER * k, l.radius * scale) / scale.max(0.01),
            shadow,
            shade: Shade { bright: shade.bright, solid: (shade.solid.0 * s.solid, shade.solid.1 * s.solid) },
        }
    }

    fn draw_sheet(&self, i: usize, view: &ID3D11RenderTargetView, area: RECT) -> Result<()> {
        let s = &self.sheets[i];
        let picture = s.picture().unwrap_or(&self.blank);
        self.tilter.draw(&self.card.painter, view, (area.right - area.left, area.bottom - area.top), picture, &self.drawn(s, (area.left, area.top)))
    }

    /// The icons of a stack, where its sheets are now.
    fn draw_icons(&mut self, stack: usize, view: &ID3D11RenderTargetView, area: RECT) -> Result<()> {
        let (k, d) = (self.display.k, self.display);
        let s = &self.stacks[stack];
        let age = self.fresh.get(&s.group).copied().unwrap_or(10.0);
        let solid = ((age - ICON_WAIT) / ICON_FADE).clamp(0.0, 1.0);
        let seen = s.sheets.iter().filter(|s| !s.hidden).filter_map(|p| self.sheets.iter().find(|s| s.id == p.id)).map(|s| s.motion.pose().quad(d.horizon()));
        let places = ui::icons(seen, s.programs.len());
        let programs = s.programs.clone();
        if solid == 0.0 {
            return Ok(());
        }
        for (program, r) in programs.iter().zip(places) {
            let Some(picture) = self.icon(program) else { continue };
            // The square on it does not reach its edges: there is room for its shadow.
            let side = r.w / crate::gfx::bitmap::BODY;
            let r = Rect::new(r.cx() - side * 0.5, r.cy() - side * 0.5 + side / 128.0, side, side).scale(k).shift((d.corner().0 - area.left) as f32, (d.corner().1 - area.top) as f32);
            let q = Quad { left: r.x, right: r.right(), near: (r.y, r.bottom()), far: (r.y, r.bottom()) };
            let drawn = Drawn { quad: q, horizon: 0.0, size: (r.w, r.h), radius: 0.0, shadow: Shadow::default(), shade: Shade { bright: (1.0, 1.0), solid: (solid, solid) } };
            self.tilter.draw(&self.card.painter, view, (area.right - area.left, area.bottom - area.top), &picture, &drawn)?;
        }
        Ok(())
    }

    /// Whether none of the sheets of a stack that can be seen is in its place in the strip.
    fn is_aloft(&self, stack: &Stack) -> bool {
        stack.sheets.iter().filter(|s| !s.hidden).all(|p| self.sheets.iter().any(|s| s.id == p.id && s.air))
    }

    fn draw_air(&mut self) -> Result<()> {
        let hand = self.hand.as_ref().map(|h| h.id);
        // What lies there: the sheets of those that go, the ones last used on top, then those that come, then the hand.
        let flies = |s: &Sheet| s.air && s.picture().is_some() && (s.covers || !matches!(s.real, Real::Leaves(_, None)));
        let at = |id: isize| self.sheets.iter().position(|s| s.id == id && flies(s) && Some(id) != hand);
        let mut groups: Vec<&Group> = self.groups.strip().iter().collect();
        groups.sort_by_key(|g| g.used);
        let mut order: Vec<usize> = groups.iter().flat_map(|g| g.windows.iter().rev().filter_map(|id| at(*id))).collect();
        order.extend(self.groups.stage().iter().rev().filter_map(|id| at(*id)));
        order.extend(hand.and_then(|id| self.sheets.iter().position(|s| s.id == id)));
        let stacks: Vec<usize> = (0..self.stacks.len()).filter(|i| self.is_aloft(&self.stacks[*i])).collect();
        if order.is_empty() {
            if std::mem::replace(&mut self.is_air_shown, false) {
                // Empty first, or what was there last would be seen for a moment the next time.
                self.tilter.clear(&self.card.painter, &self.air.view);
                unsafe {
                    self.air.chain.Present(1, DXGI_PRESENT(0)).ok()?;
                    self.given.push(self.air.ready);
                    let _ = ShowWindow(self.air.window, SW_HIDE);
                }
            }
            return Ok(());
        }
        let (view, area) = (self.air.view.clone(), self.air.area);
        self.tilter.clear(&self.card.painter, &view);
        let coming: Vec<usize> = order.iter().copied().filter(|i| self.is_out(self.sheets[*i].id) || Some(self.sheets[*i].id) == hand).collect();
        for i in order.iter().filter(|i| !coming.contains(i)) {
            self.draw_sheet(*i, &view, area)?;
        }
        for s in stacks {
            self.draw_icons(s, &view, area)?;
        }
        for i in &coming {
            self.draw_sheet(*i, &view, area)?;
        }
        unsafe { self.air.chain.Present(1, DXGI_PRESENT(0)).ok()? };
        self.given.push(self.air.ready);
        for i in order {
            self.sheets[i].drawn.get_or_insert_with(Instant::now);
        }
        if !std::mem::replace(&mut self.is_air_shown, true) {
            // Not shown and then put in its place: for a moment it would be in front of what is in front of it.
            self.level_air();
        }
        Ok(())
    }

    /// Puts what flies in front of all windows, or behind those that stay on the stage.
    fn level_air(&self) {
        if !self.is_air_shown {
            return;
        }
        let stays: Vec<HWND> = self.sheets.iter().filter(|s| s.real == Real::There || !s.air && matches!(s.real, Real::Returns(..))).map(|s| hwnd(s.id)).collect();
        let comes = !self.leaving && self.sheets.iter().any(|s| s.air && self.is_out(s.id)) || self.hand.is_some();
        let under = if comes || stays.is_empty() { None } else { genie::in_order().filter(|h| stays.contains(h)).last() };
        match under {
            Some(h) => lie(self.air.window, h, true),
            None => lie_in_front(self.air.window, true),
        }
    }

    fn draw_ground(&mut self) -> Result<()> {
        if !std::mem::replace(&mut self.dirty, false) {
            return Ok(());
        }
        let rests = self.sheets.iter().filter(|s| s.is_down()).all(|s| s.motion.pose() == s.goal);
        let empty = self.stacks.is_empty() || self.place == Place::Gone && rests;
        let (view, area) = (self.ground.view.clone(), self.ground.area);
        self.tilter.clear(&self.card.painter, &view);
        if !empty {
            for i in 0..self.stacks.len() {
                let sheets: Vec<usize> = self.stacks[i].sheets.iter().rev().filter(|s| !s.hidden).filter_map(|p| self.sheets.iter().position(|s| s.id == p.id && s.is_down())).collect();
                for s in sheets {
                    self.draw_sheet(s, &view, area)?;
                }
                if !self.is_aloft(&self.stacks[i]) {
                    self.draw_icons(i, &view, area)?;
                }
            }
        }
        unsafe { self.ground.chain.Present(1, DXGI_PRESENT(0)).ok()? };
        self.given.push(self.ground.ready);
        if self.is_ground_shown == empty {
            self.is_ground_shown = !empty;
            if empty {
                let _ = unsafe { ShowWindow(self.ground.window, SW_HIDE) };
            } else {
                self.level_strip();
            }
        }
        Ok(())
    }

    /// Behind all windows, or in front of them.
    fn level_strip(&self) {
        // The upper one first: the other one then goes behind it.
        let own = [(self.mask.hwnd, false), (self.ground.window, self.is_ground_shown)];
        for (h, shown) in own {
            if self.place == Place::Over || self.place == Place::Gone && self.flat {
                lie_in_front(h, shown);
            } else {
                lie(h, HWND_NOTOPMOST, false);
                lie(h, HWND_BOTTOM, shown);
            }
        }
    }

    /// Where the strip can be clicked, and the edge of the display where it can be called.
    fn show_mask(&mut self) {
        let now = (self.stacks.clone(), self.place);
        if self.masked.as_ref() == Some(&now) {
            return;
        }
        let (d, area, horizon) = (self.display, self.ground.area, self.display.horizon());
        let gone = self.place == Place::Gone || self.stacks.is_empty();
        if gone {
            self.mask.hide();
        } else {
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            let mut c = Canvas::new(w, h);
            let down = (area.top - d.whole.top) as f32;
            for s in &self.stacks {
                let quads: Vec<Quad> = s.sheets.iter().filter(|s| !s.hidden).map(|s| s.pose.quad(horizon)).collect();
                for r in ui::icons(quads.iter().copied(), s.programs.len()) {
                    c.catch_clicks(r.scale(d.k).shift(0.0, -down));
                }
                for q in quads {
                    for x in (q.left * d.k).max(0.0) as i32..((q.right * d.k) as i32).min(w) {
                        let part = (x as f32 / d.k - q.left) / (q.right - q.left);
                        let edge = |a: f32, b: f32| (a + (b - a) * part) * d.k - down;
                        let top = edge(q.near.0, q.far.0);
                        c.catch_clicks(Rect::new(x as f32, top, 1.0, edge(q.near.1, q.far.1) - top));
                    }
                }
            }
            self.mask.show(&c, area.left, area.top);
        }
        self.masked = Some(now);
        self.level_strip();
        self.show_edge();
    }

    /// The last column of pixels calls the strip while that is gone. A game or a film has the display for itself: even one
    /// pixel of ours in front of it would cost it some of its speed.
    fn show_edge(&mut self) {
        let area = self.ground.area;
        let calls = self.place == Place::Gone && !self.stacks.is_empty() && !self.leaving && full::stage_on(self.display.id) == 0;
        if calls && !self.is_edge_shown {
            let mut c = Canvas::new(1, (area.bottom - area.top).max(1));
            c.catch_clicks(Rect::new(0.0, 0.0, 1.0, c.h as f32));
            self.edge.show(&c, area.left, area.top);
        } else if !calls {
            self.edge.hide();
        }
        self.is_edge_shown = calls;
    }

    /// The displays have changed, or the room on them.
    fn measure(&mut self) {
        let new = Display::at(self.spot);
        if new == self.display {
            return;
        }
        self.display = new;
        self.beat = beat::Beat::new();
        self.renew_surfaces();
        for s in self.sheets.iter_mut().filter(|s| s.real != Real::There) {
            // Windows has another place for it now.
            s.loose = true;
            if let Some(f) = genie::frame_once_restored(s.id) {
                s.frame = f;
            }
        }
        (self.masked, self.hand, self.press) = (None, None, None);
        self.arrange();
        for s in self.sheets.iter_mut().filter(|s| s.is_down()) {
            s.motion = Motion::at(s.goal);
        }
        self.scan_in(CALM);
    }

    fn renew_surfaces(&mut self) {
        if let Ok(new) = surfaces(&self.card, &self.display) {
            self.take_surfaces(new);
        }
    }

    fn take_surfaces(&mut self, (air, ground): (Surface, Surface)) {
        self.given.clear();
        (self.air, self.ground) = (air, ground);
        (self.is_air_shown, self.is_ground_shown, self.is_edge_shown, self.dirty) = (false, false, false, true);
    }

    fn start_over(&mut self) {
        let Ok(card) = Card::new() else { return };
        let (Ok(tilter), Ok(blank)) = (Tilter::new(&card.painter), card.painter.shrinkable(4, 4, &[[236, 236, 236, 255]; 16])) else { return };
        // The old surfaces are of no use with the new card: without new ones it is tried again.
        let Ok(new) = surfaces(&card, &self.display) else { return };
        (self.card, self.tilter, self.blank) = (card, tilter, blank);
        self.icons.clear();
        self.shooting.clear();
        self.sheets.iter_mut().for_each(|s| (s.small, s.full) = (None, None));
        self.take_surfaces(new);
        let all: Vec<isize> = self.sheets.iter().filter(|s| s.real != Real::There).map(|s| s.id).collect();
        all.into_iter().for_each(|id| self.shoot(id));
    }
}

/// The surface on which windows fly, as large as the display, and the one of the strip.
fn surfaces(card: &Card, d: &Display) -> Result<(Surface, Surface)> {
    let wide = (ui::WIDTH * d.k).ceil() as i32;
    let strip = RECT { right: (d.corner().0 + wide).min(d.whole.right), left: d.corner().0, ..d.room };
    Ok((Surface::new(card, d.whole, HWND_TOPMOST)?, Surface::new(card, strip, HWND_TOPMOST)?))
}

fn can_be_minimized(h: HWND) -> bool {
    WINDOW_STYLE(unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32).contains(WS_MINIMIZEBOX)
}

fn is_cloaked(id: isize) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd(id), DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
    cloaked != 0
}

fn is_desktop_at((x, y): (i32, i32)) -> bool {
    full::is_desktop(&apps::class_of(unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }))
}

/// The program of a window that can be put away and brought back like any other. Nothing for all that is left alone: what cannot
/// be minimized, what must not be on pictures, and programs that run as administrator.
fn program_of(id: isize) -> Option<String> {
    let h = hwnd(id);
    unsafe {
        let mut secret = 0;
        let hidden = GetWindowDisplayAffinity(h, &mut secret).is_ok() && secret != 0;
        if !can_be_minimized(h) || hidden || !snap::may_be_moved(id) {
            return None;
        }
    }
    apps::id_of(h)
}

#[cfg(test)]
mod tests;
