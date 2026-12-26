//! The three buttons of a Mac on every window, over the ones that it has at its upper right corner. Nothing is changed about
//! the windows: right above each lies a small window of ours that goes wherever it goes. How that looks is in
//! `ui/corner.rs`.
//!
//! A thread of its own does it, so that nothing the Dock draws can hold up a button whose window is being dragged. It
//! sleeps until Windows says that something has happened to a window.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, INFINITE, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
#[cfg(test)]
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::beat::Beat;
use super::finder::tiles::Tiles;
use super::window::{self, Event, Input, Layer};
use super::{actions, apps, cursor, finder, full, genie, held, lights, snap, split, system, trace};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::text::Text;
use crate::ui::corner::{self, Look, Zone};
use crate::ui::finder::GREEN_LINGER;
use crate::ui::full::Choice;
use crate::ui::lights::Lights;

/// When its title is looked at after a window has come to the front or left it, in milliseconds.
const LOOKS: [u64; 12] = [0, 25, 50, 80, 110, 150, 190, 240, 290, 350, 500, 700];
/// And after the whole computer has changed between dark and light: programs paint themselves anew when they get round to it.
const REPAINTS: [u64; 10] = [0, 90, 200, 330, 480, 650, 850, 1100, 1500, 2200];
/// When it is looked at once more after its colours have changed by themselves.
const ONCE_MORE: Duration = Duration::from_millis(400);
/// For how long the buttons may lie above everything after the yellow one went down.
const LIFTED: Duration = Duration::from_millis(1500);
/// How often the title of the window in front is looked at while nothing happens, and those of the others.
const SOMETIMES: Duration = Duration::from_secs(3);
const SELDOM: Duration = Duration::from_secs(20);
/// Windows whose content reaches up to their upper edge and that all the same have the buttons of Windows.
const FRAMES: [&str; 5] = ["CabinetWClass", "Notepad", "ApplicationFrameWindow", "WinUIDesktopWin32WindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"];
/// So often buttons are looked for on a picture before it is left to Windows to say where they are.
const TRIES: u32 = 4;
/// While a window moves none is looked at: that takes as long as a picture of the display, and the buttons would stay behind.
const REST: Duration = Duration::from_millis(250);
/// Windows are not counted more often than this.
const PAUSE: Duration = Duration::from_millis(12);
/// And not more often than this because of what most likely has nothing to do with them.
const LAZY: Duration = Duration::from_secs(2);
/// Smaller windows have no room for the buttons.
const LEAST: i32 = 170;

/// Works for as long as it is there.
pub struct Corners(u32);

impl Corners {
    /// `hand` lets windows fly into the Dock. `only` is for trying things out: all windows but this one are left alone.
    pub fn start(hand: Option<genie::Hand>, only: Option<isize>) -> Option<Corners> {
        let (tell, told) = channel();
        std::thread::Builder::new()
            .name("corners".into())
            .spawn(move || unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                // It has next to nothing to do, but that at once.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                window::register();
                let _ = tell.send(GetCurrentThreadId());
                Keeper::new(hand, only).run();
            })
            .ok()?;
        told.recv().ok().map(Corners)
    }
}

impl Drop for Corners {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// For every window what the thread that lets it fly has to put on its picture, and where.
static STAMPS: Mutex<Vec<(isize, Stamp)>> = Mutex::new(Vec::new());

/// The buttons as a solid picture, and how far from the right edge of a window and the upper one that lies.
type Stamp = (Canvas, i32, i32);

/// Calls `f` with what belongs on the picture of a window.
pub fn with_stamp<T>(id: isize, f: impl FnOnce(Option<(&Canvas, i32, i32)>) -> T) -> T {
    let all = STAMPS.lock().unwrap_or_else(PoisonError::into_inner);
    f(all.iter().find(|s| s.0 == id).map(|s| (&s.1.0, s.1.1, s.1.2)))
}

thread_local! {
    static HEARD: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
    /// The windows that have buttons of ours, whether they can be seen or not.
    static OURS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// Something has happened to other windows or to parts of them: now and then all are counted because of that too, for one
    /// that has got a title or has grown.
    static LATER: Cell<bool> = const { Cell::new(false) };
    /// There is something to do before the time is up.
    static NEWS: Cell<bool> = const { Cell::new(false) };
}

/// Whether something has to be done at once. All windows are counted for that, which takes some milliseconds.
fn concerns_us(event: u32, h: HWND) -> bool {
    match event {
        // What is gone has no relatives any more, and one without buttons is not missed.
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_DESTROY => OURS.with_borrow(|o| o.contains(&(h.0 as isize))),
        EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_REORDER => unsafe { GetAncestor(h, GA_ROOT) == h },
        _ => true,
    }
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    let id = h.0 as isize;
    // Everything that happens to any window of the desktop and to all of its parts comes by here, and every step of the mouse.
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    if !concerns_us(event, h) {
        if !LATER.replace(true) {
            NEWS.set(true);
        }
    } else {
        HEARD.with_borrow_mut(|v| {
            if v.last() != Some(&(event, id)) {
                v.push((event, id));
            }
        });
    }
}

fn hwnd(id: isize) -> HWND {
    HWND(id as *mut _)
}

fn has<T: Default>(id: isize, what: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut t = T::default();
    unsafe { DwmGetWindowAttribute(hwnd(id), what, (&raw mut t).cast(), size_of::<T>() as u32) }.ok().map(|_| t)
}

fn is_on_top(h: HWND) -> bool {
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32).contains(WS_EX_TOPMOST)
}

fn lie(own: HWND, after: HWND) {
    let _ = unsafe { SetWindowPos(own, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
}

/// What is seen of a window: without the invisible border by which it can be resized, and without what a maximized one has
/// beyond the edges of the room for it. For programs from the Store Windows itself forgets to take that off at the top.
fn frame_of(id: isize) -> Option<RECT> {
    let mut f = has::<RECT>(id, DWMWA_EXTENDED_FRAME_BOUNDS)?;
    if unsafe { IsZoomed(hwnd(id)) }.as_bool() {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(MonitorFromRect(&f, MONITOR_DEFAULTTONEAREST), &mut i) }.as_bool() {
            (f.left, f.top) = (f.left.max(i.rcWork.left), f.top.max(i.rcWork.top));
        }
    }
    Some(f)
}

/// The display on which most of a window is, and how many pixels a point has there. A program that knows nothing of such
/// displays would say that it is one.
fn display_of(r: &RECT) -> (RECT, f32) {
    unsafe {
        let m = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        (i.rcMonitor, x as f32 / 96.0)
    }
}

/// Whether a window has a title in which the buttons can be, and what they can do.
fn lights_for(id: isize) -> Option<Lights> {
    let h = hwnd(id);
    let style = WINDOW_STYLE(unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32);
    if finder::is_own(id) || !style.contains(WS_CAPTION) {
        return None;
    }
    Some(apps::lights_of(h, false)).filter(|l| *l != Lights::default())
}

/// A part of the screen that is to be looked at: left, top, width and height.
type Area = (i32, i32, i32, i32);

/// A picture of the screen takes as long as one of the display, and twice that at times. Meanwhile a window may come to
/// the front, and its buttons have to be there with it: so somebody else takes them.
struct Order {
    id: isize,
    area: Area,
    k: f32,
    what: What,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    /// Where the window has its own buttons.
    Buttons,
    /// The same for one that lies behind others: it is asked for a picture of itself.
    Hidden,
    /// The colours of its title.
    Title,
}

enum Seen {
    Buttons(Option<Zone>),
    Title(Vec<[u8; 4]>),
}

/// The upper right corner of a window from a picture that it gives of itself; nothing is found on an empty one.
fn portrait_of(id: isize, w: i32, h: i32) -> Vec<[u8; 4]> {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd(id), &mut r) };
    let f = frame_of(id).unwrap_or(r);
    window::portrait(hwnd(id), (r.right - r.left, r.bottom - r.top), (r.right - f.right, f.top - r.top), (w, h)).unwrap_or_else(|| vec![[0; 4]; (w * h) as usize])
}

/// Windows of the same kind have the same buttons in the same place, and titles of the same colours.
#[derive(Clone, PartialEq)]
struct Kind {
    program: Option<String>,
    class: String,
    style: u32,
    zoomed: bool,
    k: f32,
}

struct Known {
    kind: Kind,
    zone: Zone,
    rows: [Vec<[u8; 4]>; 2],
}

struct Camera {
    ask: Sender<Order>,
    told: Receiver<(isize, Area, Seen)>,
}

impl Camera {
    fn new() -> Camera {
        let (ask, asked) = channel::<Order>();
        let (tell, told) = channel();
        let thread = unsafe { GetCurrentThreadId() };
        let _ = std::thread::Builder::new().name("camera".into()).spawn(move || {
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            for o in asked {
                let began = Instant::now();
                let (x, y, w, h) = o.area;
                let px = if o.what == What::Hidden { portrait_of(o.id, w, h) } else { window::capture(x, y, w, h) };
                let seen = match o.what {
                    What::Buttons | What::Hidden => Seen::Buttons(corner::find(&px, w as usize, o.k)),
                    What::Title => Seen::Title(corner::ground_row(&px, w as usize, o.k)),
                };
                trace::note("circles: a look at a window", began);
                if tell.send((o.id, o.area, seen)).is_err() {
                    return;
                }
                let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
            }
        });
        Camera { ask, told }
    }
}

/// The colours of a title may be others now: it is looked at until it has surely been painted anew.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Repaint {
    since: Instant,
    looks: usize,
    /// It is covered. As soon as something else moves it may be seen, with its old colours or with new ones.
    hidden: bool,
}

impl Repaint {
    fn new(since: Instant) -> Repaint {
        Repaint { since, looks: 0, hidden: false }
    }

    /// Only one more look, a moment later.
    fn once(now: Instant) -> Repaint {
        let looks = REPAINTS.len() - 1;
        Repaint { since: now + ONCE_MORE - Duration::from_millis(REPAINTS[looks]), looks, hidden: false }
    }

    fn due(&self) -> Option<Instant> {
        (!self.hidden).then(|| self.since + Duration::from_millis(REPAINTS[self.looks]))
    }

    /// Somebody looks now, if there is something to be seen. What was missed meanwhile is not made up for.
    fn looked(self, seen: bool, now: Instant) -> Option<Repaint> {
        if !seen {
            return Some(Repaint { hidden: true, ..self });
        }
        let next = (self.looks + 1..REPAINTS.len()).find(|n| self.since + Duration::from_millis(REPAINTS[*n]) > now);
        next.map(|looks| Repaint { looks, ..self })
    }
}

/// The buttons of one window.
struct Group {
    id: isize,
    layer: Layer,
    lights: Lights,
    /// The window as programs know it, and what is seen of it.
    whole: RECT,
    frame: RECT,
    zoomed: bool,
    k: f32,
    /// Where the window has its own buttons. Until that is known there are none of ours.
    zone: Option<Zone>,
    /// How often they have been looked for in vain.
    vain: u32,
    canvas: Canvas,
    row: Vec<[u8; 4]>,
    /// The last colours of the title without the keyboard and with it.
    rows: [Vec<[u8; 4]>; 2],
    active: bool,
    drawn: Option<Look>,
    /// When its window appeared or began to pass into another size.
    since: Instant,
    /// When it came back after it could not be seen.
    back: Option<Instant>,
    moved: Instant,
    /// How often its title has been looked at since that moment.
    looks: (Instant, u32),
    repaint: Option<Repaint>,
    /// One look more was taken because its colours had changed: another change is no reason for the next one.
    twice: bool,
    /// What is being looked at now, and since when.
    asked: Option<(Area, Instant)>,
    program: Option<String>,
    /// Whether it has been asked for a picture of itself.
    printed: bool,
    /// Since when its buttons lie above everything: the picture that flies into the Dock is put between them and the
    /// window while the yellow one is still held down.
    lifted: Option<Instant>,
}

impl Group {
    fn new(id: isize, lights: Lights) -> Option<Group> {
        let layer = Layer::among_others(w!("Orchard Buttons")).ok()?;
        let now = Instant::now();
        let none = RECT::default();
        let mut g = Group { id, layer, lights, whole: none, frame: none, zoomed: false, k: 0.0, zone: None, vain: 0, canvas: Canvas::new(1, 1), row: Vec::new(), rows: Default::default(), active: false, drawn: None, since: now, back: None, moved: now - REST, looks: (now, 0), repaint: None, twice: false, asked: None, program: genie::program_of(id), printed: false, lifted: None };
        g.layer.set_alpha(0);
        g.follow().then_some(g)
    }

    /// Goes where its window is now. `false` when that is nowhere.
    fn follow(&mut self) -> bool {
        let mut whole = RECT::default();
        if unsafe { GetWindowRect(hwnd(self.id), &mut whole) }.is_err() {
            return false;
        }
        let zoomed = unsafe { IsZoomed(hwnd(self.id)) }.as_bool();
        if self.k > 0.0 && zoomed == self.zoomed {
            if whole != self.whole {
                // First of all: every moment counts while it is dragged, and only `dwm` can tell what is seen of it. That
                // has not changed.
                let (f, w) = (self.frame, self.whole);
                self.frame = RECT { left: whole.left + f.left - w.left, top: whole.top + f.top - w.top, right: whole.right + f.right - w.right, bottom: whole.bottom + f.bottom - w.bottom };
                self.whole = whole;
                self.go();
                // Where it is now the wallpaper may shine through it in other colours.
                (self.moved, self.looks) = (Instant::now(), (Instant::now(), 0));
                self.scale(display_of(&self.frame).1);
            }
        } else {
            let Some(frame) = frame_of(self.id) else { return false };
            (self.whole, self.frame, self.zoomed) = (whole, frame, zoomed);
            self.scale(display_of(&frame).1);
            self.looks = (Instant::now(), 0);
            // Windows lets it grow or shrink for a moment. One that has just come back only tells late that it is maximized.
            if self.back.is_none_or(|b| b.elapsed() > Duration::from_millis(600)) {
                self.since = Instant::now();
            }
            self.put_zone(None);
            self.go();
        }
        self.frame.right - self.frame.left >= LEAST
    }

    /// Its window can be seen again. If it is as it was, its buttons are there at once: under the picture that flies out of
    /// the Dock, so that nobody sees those of Windows in between.
    fn come_back(&mut self) -> bool {
        let now = Instant::now();
        (self.moved, self.back, self.since, self.drawn) = (now - REST, Some(now), now - Duration::from_secs(1), None);
        self.repaint = self.repaint.map(|_| Repaint::new(now));
        self.follow()
    }

    fn at(&self) -> (i32, i32) {
        (self.frame.right - self.canvas.w, self.frame.top)
    }

    fn go(&self) {
        let (x, y) = self.at();
        let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING | SWP_NOREDRAW | SWP_NOCOPYBITS;
        let _ = unsafe { SetWindowPos(self.layer.hwnd, None, x, y, 0, 0, how) };
    }

    fn scale(&mut self, k: f32) {
        if k != self.k {
            self.k = k;
            self.put_zone(None);
        }
    }

    /// Where Windows says that the buttons are, for windows on which it draws them. It also says so for others, whose
    /// programs draw them in another place.
    fn told(&self) -> Option<Zone> {
        let mut client = POINT::default();
        let _ = unsafe { ClientToScreen(hwnd(self.id), &mut client) };
        let class = apps::class_of(hwnd(self.id));
        if (client.y - self.frame.top) as f32 <= 20.0 * self.k && !FRAMES.contains(&class.as_str()) {
            return None;
        }
        let b = has::<RECT>(self.id, DWMWA_CAPTION_BUTTON_BOUNDS)?;
        if class == "ApplicationFrameWindow" {
            // For programs from the Store only the height is told, and it is right for maximized ones as it is.
            return Zone::new(138.0, b.bottom as f32 / self.k);
        }
        // Windows counts from the edges of the window, which may be out of sight.
        Zone::new((self.frame.right - self.whole.left - b.left) as f32 / self.k, (b.bottom + self.whole.top - self.frame.top) as f32 / self.k).filter(|_| b.right - b.left > 20)
    }

    fn put_zone(&mut self, zone: Option<Zone>) {
        if zone == self.zone {
            return;
        }
        self.zone = zone;
        (self.drawn, self.vain) = (None, 0);
        self.row.clear();
        self.rows = Default::default();
        match zone {
            Some(z) => {
                let (w, h) = z.size(self.k);
                self.canvas = Canvas::new(w, h);
            }
            None => self.layer.hide(),
        }
    }

    /// Lies right above its window: whatever covers that covers the buttons too.
    fn level(&self) {
        if self.lifted.is_some_and(|l| l.elapsed() < LIFTED) {
            return;
        }
        let above = |h: HWND| unsafe { GetWindow(h, GW_HWNDPREV) }.unwrap_or_default();
        let (window, own) = (hwnd(self.id), self.layer.hwnd);
        let next = above(window);
        if next == own {
            return;
        }
        let top = is_on_top(window);
        if is_on_top(own) && !top {
            lie(own, HWND_NOTOPMOST);
        }
        lie(own, if next.is_invalid() || is_on_top(next) && !top { HWND_TOP } else { next });
    }

    /// Whether the window itself, or what lies on it, is at a point of the screen.
    fn is_seen(&self, x: i32, y: i32) -> bool {
        let h = unsafe { WindowFromPoint(POINT { x, y }) };
        h == self.layer.hwnd || unsafe { GetAncestor(h, GA_ROOT) } == hwnd(self.id)
    }

    /// Where to look for the buttons on the window, as soon as they can be seen.
    fn search(&mut self) -> Option<Area> {
        let (w, h) = ((corner::SEARCH.0 * self.k) as i32, (corner::SEARCH.1 * self.k) as i32);
        let (x, y) = (self.frame.right - w, self.frame.top);
        let near = (10.0 * self.k) as i32;
        if self.is_seen(x + w - near, y + near) {
            // Another window may cover some of it.
            let whole = self.frame.right - self.frame.left > w && self.is_seen(x, y + near) && self.is_seen(x + w / 2, y + h - 1) && self.is_seen(x + w - near, y + h - 1);
            if whole {
                return Some((x, y, w, h));
            }
            self.found(None);
        }
        None
    }

    fn found(&mut self, zone: Option<Zone>) {
        let vain = self.vain + 1;
        self.put_zone(zone.or_else(|| self.told().filter(|_| vain >= TRIES)));
        self.vain = vain;
        self.go();
    }

    fn kind(&self) -> Kind {
        let style = unsafe { GetWindowLongPtrW(hwnd(self.id), GWL_STYLE) } as u32 & (WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME).0;
        Kind { program: self.program.clone(), class: apps::class_of(hwnd(self.id)), style, zoomed: self.zoomed, k: self.k }
    }

    /// Takes over what is known from other windows of its kind, for as long as it has not been looked at itself.
    fn learn(&mut self, all: &[Known]) {
        if self.zone.is_some() && !self.row.is_empty() {
            return;
        }
        let kind = self.kind();
        if let Some(known) = all.iter().find(|a| a.kind == kind) {
            if self.zone.is_none() {
                self.put_zone(Some(known.zone));
                self.go();
            }
            if self.zone == Some(known.zone) && self.row.is_empty() {
                let (own, other) = (&known.rows[self.active as usize], &known.rows[!self.active as usize]);
                self.row = if own.is_empty() { other.clone() } else { own.clone() };
            }
        }
    }

    /// Where the colours of the title are, if it can be seen there.
    fn title(&self) -> Option<Area> {
        self.zone?;
        let ((x, y), beside, (w, h)) = (self.at(), (corner::BESIDE * self.k) as i32, (self.canvas.w, self.canvas.h));
        let upper = y + (corner::SAMPLE * self.k) as i32;
        let there = self.is_seen(x - beside, upper) && self.is_seen(x + w - (6.0 * self.k) as i32, upper);
        // Another window may cover all but its upper edge.
        there.then(|| (x - beside, y, w + beside, if self.is_seen(x - beside, y + h - 1) { h } else { upper - y + 4 }))
    }

    /// Somebody has looked. If the window has gone on since, that is worth nothing.
    fn take(&mut self, area: Area, seen: Seen) {
        if self.asked.take().is_none_or(|a| a.0 != area) {
            return;
        }
        match seen {
            Seen::Buttons(zone) if self.zone.is_none() => {
                self.found(zone);
                // Its colours at once. Where nothing was found the count goes on: else it would be looked at for ever.
                if self.zone.is_some() {
                    self.looks = (Instant::now(), 0);
                }
            }
            Seen::Title(row) => self.colour(row),
            _ => {}
        }
    }

    fn colour(&mut self, row: Vec<[u8; 4]>) {
        if let Some(zone) = self.zone.filter(|_| row.len() == self.canvas.w as usize) {
            self.rows[self.active as usize].clone_from(&row);
            if row != self.row {
                if !self.row.is_empty() && self.looks.1 as usize >= LOOKS.len() && self.repaint.is_none() && !std::mem::replace(&mut self.twice, true) {
                    // Nothing was known of that: the program may be in the middle of it.
                    self.repaint = Some(Repaint::once(Instant::now()));
                }
                (self.row, self.drawn) = (row, None);
                let stamp = corner::stamp(self.lights, zone, &self.row, self.k);
                let mut all = STAMPS.lock().unwrap_or_else(PoisonError::into_inner);
                // A minimized window has no buttons, but it comes back with them.
                all.retain(|s| s.0 != self.id && unsafe { IsWindow(Some(hwnd(s.0))) }.as_bool());
                all.push((self.id, stamp));
            }
        }
    }

    /// The window has got or lost the keyboard. Its title has other colours then, which may not be seen at the moment.
    fn activate(&mut self, active: bool) {
        if std::mem::replace(&mut self.active, active) != active {
            let known = &self.rows[active as usize];
            if !known.is_empty() && *known != self.row {
                (self.row, self.drawn) = (known.clone(), None);
            }
            self.looks = (Instant::now(), 0);
        }
    }

    /// All programs change their colours. Those that are shown now stay until others are seen.
    fn may_repaint(&mut self) {
        (self.rows, self.repaint) = (Default::default(), Some(Repaint::new(Instant::now())));
    }

    /// Something has moved, and the title may be seen again.
    fn uncover(&mut self) {
        self.repaint = self.repaint.map(|r| if r.hidden { Repaint::new(Instant::now()) } else { r });
    }

    /// Returns after which time the title is to be looked at again.
    fn look_again(&mut self, camera: &Camera, calm: Instant) -> Duration {
        let planned = |g: &Group| {
            let n = g.looks.1;
            if g.zone.is_none() && n < 12 {
                // Not before the window is there as a whole.
                g.since + Duration::from_secs_f32(corner::LATER + n as f32 * 0.12)
            } else {
                // After a change its colours pass into others.
                g.looks.0 + LOOKS.get(n as usize).map_or(if g.active { SOMETIMES } else { SELDOM }, |t| Duration::from_millis(*t))
            }
        };
        let extra = |g: &Group| g.repaint.filter(|_| g.zone.is_some()).and_then(|r| r.due());
        let next = |g: &Group| {
            let due = extra(g).map_or(planned(g), |e| e.min(planned(g)));
            due.max(calm).max(g.asked.map_or(calm, |a| a.1 + Duration::from_millis(300)))
        };
        let now = Instant::now();
        if now >= next(self) {
            let (planned, extra) = (now >= planned(self), extra(self).is_some_and(|e| now >= e));
            // Right after a window has changed its size, what is seen of it may still be told as it was before.
            if let Some(f) = frame_of(self.id).filter(|f| *f != self.frame) {
                let _ = unsafe { GetWindowRect(hwnd(self.id), &mut self.whole) };
                self.frame = f;
            }
            // When the displays change, Windows moves all windows by itself, ours too.
            let mut own = RECT::default();
            if unsafe { GetWindowRect(self.layer.hwnd, &mut own) }.is_ok() && (own.left, own.top) != self.at() {
                self.go();
            }
            let (mut area, mut what) = if self.zone.is_none() { (self.search(), What::Buttons) } else { (self.title(), What::Title) };
            if self.zone.is_none() && area.is_none() && self.looks.1 >= 6 && !self.printed {
                // It lies behind others, and may come to the front at any time.
                self.printed = true;
                let (w, h) = ((corner::SEARCH.0 * self.k) as i32, (corner::SEARCH.1 * self.k) as i32);
                (area, what) = (Some((self.frame.right - w, self.frame.top, w, h)), What::Hidden);
            }
            self.asked = area.map(|a| (a, Instant::now()));
            if let Some(area) = area {
                let _ = camera.ask.send(Order { id: self.id, area, k: self.k, what });
            }
            if extra {
                self.repaint = self.repaint.and_then(|r| r.looked(area.is_some(), now));
            }
            if planned {
                self.twice &= extra;
                self.looks = if (self.looks.1 as usize) < LOOKS.len() { (self.looks.0, self.looks.1 + 1) } else { (Instant::now(), self.looks.1) };
            }
        }
        next(self).saturating_duration_since(Instant::now())
    }

    fn show(&mut self, look: Look) {
        let Some(zone) = self.zone.filter(|_| !self.row.is_empty()) else { return };
        if self.drawn != Some(look) {
            corner::paint(&mut self.canvas, &look, zone, &self.row, self.k);
            let first = self.drawn.is_none();
            let (x, y) = self.at();
            self.layer.show(&self.canvas, x, y);
            self.drawn = Some(look);
            if first {
                self.level();
            }
        }
    }

    /// Returns whether the buttons have still to appear.
    fn appear(&mut self) -> bool {
        let solid = corner::solid(self.since.elapsed().as_secs_f32());
        self.layer.set_alpha((solid * 255.0).round() as u8);
        solid < 1.0
    }

    /// A point of the screen in the corner, in points.
    fn on_zone(&self, (x, y): (i32, i32)) -> Option<(Zone, f32, f32)> {
        let (left, top) = self.at();
        self.zone.map(|z| (z, (x - left) as f32 / self.k, (y - top) as f32 / self.k))
    }
}

struct Keeper {
    groups: Vec<Group>,
    /// Those of windows that cannot be seen now: minimized ones, and the ones on other desktops.
    away: Vec<Group>,
    front: isize,
    hot: Option<isize>,
    down: Option<(isize, usize)>,
    /// Since when the mouse button is up.
    up: Option<Instant>,
    /// How long the pointer has been on a green button; nothing after a click, until it has been away.
    rest: Option<Instant>,
    /// The menu under it, for which window it is, and where its display begins.
    menu: Option<(Tiles, isize, RECT, f32)>,
    then: Option<(Choice, isize)>,
    text: Option<Text>,
    hand: Option<genie::Hand>,
    only: Option<isize>,
    counted: Option<Instant>,
    /// Windows may have come, gone or changed places.
    stale: bool,
    camera: Camera,
    known: Vec<Known>,
}

impl Keeper {
    fn new(hand: Option<genie::Hand>, only: Option<isize>) -> Keeper {
        Keeper { groups: Vec::new(), away: Vec::new(), front: 0, hot: None, down: None, up: None, rest: None, menu: None, then: None, text: None, hand, only, counted: None, stale: true, camera: Camera::new(), known: Vec::new() }
    }

    fn run(mut self) {
        let hooks = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        .map(|(a, b)| unsafe { SetWinEventHook(a, b, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) });
        let (mut last, mut beat) = (Instant::now(), None);
        loop {
            let wait = if self.menu.is_none() && self.then.is_some() { 0 } else { self.step() };
            let due = (wait != INFINITE).then(|| Instant::now() + Duration::from_millis(wait as u64));
            let (told, events) = loop {
                if self.menu.is_some() {
                    beat.get_or_insert_with(Beat::new).wait();
                } else {
                    beat = None;
                    let left = due.map_or(INFINITE, |d| d.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as u32);
                    unsafe { MsgWaitForMultipleObjectsEx(None, left, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
                }
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    if m.message == WM_QUIT {
                        hooks.iter().for_each(|h| {
                            let _ = unsafe { UnhookWinEvent(*h) };
                        });
                        return;
                    }
                    unsafe { DispatchMessageW(&m) };
                }
                let (told, events): (Vec<_>, _) = (self.camera.told.try_iter().collect(), window::take_events());
                // Most of what Windows tells has nothing to do with any of the buttons: then it goes on resting.
                let news = NEWS.take() || !told.is_empty() || !events.is_empty() || HEARD.with_borrow(|h| !h.is_empty());
                if news || self.menu.is_some() || due.is_some_and(|d| Instant::now() >= d) {
                    break (told, events);
                }
            };
            self.hear(told, events);
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            last = Instant::now();
            self.run_menu(dt);
        }
    }

    /// What the camera has seen, and what has happened to windows and to the buttons.
    fn hear(&mut self, told: Vec<(isize, Area, Seen)>, events: Vec<Event>) {
        for (id, area, seen) in told {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
                g.take(area, seen);
                if let Some(zone) = g.zone {
                    let kind = g.kind();
                    self.known.retain(|k| k.kind != kind);
                    self.known.push(Known { kind, zone, rows: g.rows.clone() });
                    if self.known.len() > 60 {
                        self.known.remove(0);
                    }
                }
            }
        }
        for (event, id) in HEARD.take() {
            self.on(event, id);
        }
        let mut repaints = false;
        for e in events {
            match e {
                Event::Mouse(window, input, x, y) => self.mouse(window, input, (x, y)),
                // Dark or light, among other things. Windows tells every window of ours.
                Event::Display => repaints = true,
                _ => {}
            }
        }
        if repaints {
            self.groups.iter_mut().chain(&mut self.away).for_each(Group::may_repaint);
            self.known.iter_mut().for_each(|k| k.rows = Default::default());
        }
    }

    fn group(&mut self, id: isize) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    fn on(&mut self, event: u32, id: isize) {
        match event {
            EVENT_OBJECT_LOCATIONCHANGE => {
                let follows = self.group(id).map(Group::follow);
                self.stale |= follows == Some(false);
                if follows.is_some() {
                    self.groups.iter_mut().for_each(Group::uncover);
                }
            }
            EVENT_SYSTEM_FOREGROUND => {
                self.come_forward();
                self.stale = true;
            }
            EVENT_SYSTEM_MINIMIZESTART => self.put_away(|g| g.id == id),
            _ => self.stale = true,
        }
    }

    fn put_away(&mut self, which: impl Fn(&Group) -> bool) {
        for i in (0..self.groups.len()).rev().filter(|i| which(&self.groups[*i])).collect::<Vec<_>>() {
            let mut g = self.groups.remove(i);
            g.layer.hide();
            g.lifted = None;
            self.away.push(g);
        }
        self.away.retain(|g| unsafe { IsWindow(Some(hwnd(g.id))) }.as_bool());
    }

    fn come_forward(&mut self) {
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let before = std::mem::replace(&mut self.front, front);
        if before == front {
            return;
        }
        for g in self.groups.iter_mut().filter(|g| g.id == front || g.id == before) {
            g.level();
        }
    }

    /// Finds out which windows there are.
    fn count(&mut self) {
        let began = Instant::now();
        (self.stale, self.counted) = (false, Some(began));
        LATER.set(false);
        self.come_forward();

        let there: Vec<isize> = apps::stacked(false).into_iter().filter(|w| !w.minimized && !full::is_stage(w.hwnd) && self.only.is_none_or(|o| o == w.hwnd)).map(|w| w.hwnd).collect();
        self.put_away(|g| !there.contains(&g.id));
        for id in there {
            let Some(lights) = lights_for(id) else {
                self.groups.retain(|g| g.id != id);
                continue;
            };
            match self.group(id) {
                Some(g) => {
                    g.lights = lights;
                    if !g.follow() {
                        self.groups.retain(|g| g.id != id);
                    }
                }
                None => {
                    let known = self.away.iter().position(|g| g.id == id).map(|i| self.away.remove(i));
                    self.groups.extend(match known {
                        Some(mut g) => {
                            g.lights = lights;
                            g.come_back().then_some(g)
                        }
                        None => Group::new(id, lights),
                    });
                }
            }
        }
        for g in &mut self.groups {
            g.level();
            g.uncover();
        }
        OURS.set(self.groups.iter().chain(&self.away).map(|g| g.id).collect());
        trace::note("circles: which windows there are", began);
    }

    /// Does what is due and returns for how many milliseconds nothing else is.
    fn step(&mut self) -> u32 {
        let mut wait = INFINITE;
        if self.stale {
            match self.counted.map_or(Duration::ZERO, |c| PAUSE.saturating_sub(c.elapsed())) {
                Duration::ZERO => self.count(),
                rest => wait = rest.as_millis() as u32 + 1,
            }
        } else if LATER.get() {
            match self.counted.map_or(Duration::ZERO, |c| LAZY.saturating_sub(c.elapsed())) {
                Duration::ZERO => self.count(),
                rest => wait = rest.as_millis() as u32 + 1,
            }
        }
        if self.watch_pointer() {
            wait = wait.min(12);
        }
        let (front, hot, down) = (self.front, self.hot, self.down);
        let calm = self.groups.iter().map(|g| g.moved + REST).max().unwrap_or_else(Instant::now);
        for g in &mut self.groups {
            g.activate(g.id == front);
            g.learn(&self.known);
            let again = g.look_again(&self.camera, calm);
            wait = wait.min(again.as_millis() as u32 + 1);
            let look = Look { lights: g.lights, active: g.id == front, hot: hot == Some(g.id), down: down.filter(|d| d.0 == g.id).map(|d| d.1) };
            g.show(look);
            if g.appear() {
                wait = wait.min(7);
            }
        }
        wait
    }

    /// Returns whether the pointer is on some buttons.
    fn watch_pointer(&mut self) -> bool {
        let Some(id) = self.hot else { return false };
        let (x, y) = cursor();
        let pressed = held(VK_LBUTTON);
        // The message that it was let go may still be on its way: it says where.
        let up = *self.up.get_or_insert_with(Instant::now);
        if pressed {
            self.up = None;
        } else if up.elapsed() > Duration::from_millis(60) && self.down.take().is_some() {
            self.put_down();
        }
        let there = self.group(id).and_then(|g| {
            let on = unsafe { WindowFromPoint(POINT { x, y }) } == g.layer.hwnd;
            g.on_zone((x, y)).filter(|(z, x, y)| on && z.is_among(*x, *y))
        });
        let Some((zone, px, py)) = there else {
            if self.down.is_none() {
                (self.hot, self.rest) = (None, None);
                return false;
            }
            return true;
        };
        if zone.hit(px, py) != Some(2) {
            self.rest = Some(Instant::now());
        } else if !pressed && self.menu.is_none() && self.then.is_none() && self.rest.is_some_and(|r| r.elapsed().as_secs_f32() > GREEN_LINGER) {
            self.rest = None;
            self.open_menu(id);
        }
        true
    }

    fn mouse(&mut self, window: isize, input: Input, at: (i32, i32)) {
        if let Some((menu, id, display, k)) = self.menu.as_mut().filter(|m| m.0.owns(window)) {
            let p = ((at.0 - display.left) as f32 / *k, (at.1 - display.top) as f32 / *k);
            if input == Input::LeftUp
                && let Some(c) = menu.click(p)
            {
                self.then = Some((c, *id));
                if let Some(h) = &self.hand {
                    h.send(genie::Ask::Hover(*id));
                }
            }
            return;
        }
        let Some(g) = self.groups.iter().find(|g| g.layer.id() == window) else { return };
        let Some((zone, x, y)) = g.on_zone(at) else { return };
        let (id, lights, hit) = (g.id, g.lights, zone.hit(x, y).filter(|i| g.lights.alive(*i)));
        if self.hot != Some(id) && zone.is_among(x, y) {
            (self.hot, self.rest) = (Some(id), Some(Instant::now()));
            if id == self.front
                && lights.minimize
                && let Some(h) = &self.hand
            {
                // Its picture is taken before it is needed.
                h.send(genie::Ask::Hover(id));
            }
        }
        match (input, hit) {
            (Input::LeftDown, Some(i)) => {
                (self.down, self.rest) = (Some((id, i)), None);
                if i == 1 && id == self.front {
                    self.make_ready(id);
                }
            }
            (Input::LeftUp, _) => {
                if let Some(i) = hit.filter(|i| self.down.take() == Some((id, *i))) {
                    self.press(id, i);
                }
            }
            _ => {}
        }
    }

    /// By the time the yellow button is let go everything is there for the flight into the Dock.
    fn make_ready(&mut self, id: isize) {
        if let (Some(g), Some(h)) = (self.groups.iter_mut().find(|g| g.id == id), &self.hand) {
            g.lifted = Some(Instant::now());
            lie(g.layer.hwnd, HWND_TOPMOST);
            h.send(genie::Ask::Ready(id, true));
        }
    }

    /// The button was let go somewhere else.
    fn put_down(&mut self) {
        for g in self.groups.iter_mut().filter(|g| g.lifted.is_some()) {
            g.lifted = None;
            g.level();
        }
    }

    fn press(&mut self, id: isize, i: usize) {
        if let Some(m) = &mut self.menu {
            m.0.close();
        }
        match i {
            0 => actions::close(&[id]),
            1 if self.hand.as_ref().is_some_and(|h| h.send(genie::Ask::Minimize(vec![id]))) => {}
            1 => actions::minimize(&[id]),
            // One of the two in Split View goes back from there.
            _ if split::leave(id) => {}
            _ if snap::put(id, None) => {}
            _ => actions::zoom(id),
        }
    }

    fn open_menu(&mut self, id: isize) {
        let Some(g) = self.group(id).filter(|g| g.lights.zoom && !split::is_half(id)) else { return };
        let (display, k) = display_of(&g.frame);
        let (x, y) = g.at();
        let Some(green) = g.zone.and_then(|z| z.button(2)) else { return };
        let button = Rect::new((x - display.left) as f32 / k + green.x, (y - display.top) as f32 / k + green.y, green.w, green.h);
        let points = ((display.right - display.left) as f32 / k, (display.bottom - display.top) as f32 / k);
        self.menu = Tiles::open(button, (display.left, display.top), points, k, system::dark()).map(|t| (t, id, display, k));
    }

    fn run_menu(&mut self, dt: f32) {
        if let Some((menu, id, display, k)) = &mut self.menu {
            let (x, y) = cursor();
            let at = ((x - display.left) as f32 / *k, (y - display.top) as f32 / *k);
            if let Some(c) = menu.step(at, dt, self.text.get_or_insert_with(Text::new)) {
                self.then = Some((c, *id));
                if let Some(h) = &self.hand {
                    h.send(genie::Ask::Hover(*id));
                }
            }
            if menu.gone() {
                self.menu = None;
            }
        } else if let Some((choice, id)) = self.then.take() {
            if choice == Choice::Full && id != self.front {
                // The key for it goes to the window in front.
                actions::activate(&[id]);
            }
            lights::give(id, choice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_looked_at_until_it_has_surely_been_painted_anew() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let (mut r, mut looks) = (Some(Repaint::new(start)), Vec::new());
        while let Some(now) = r {
            let due = now.due().unwrap();
            looks.push((due - start).as_millis() as u64);
            // The picture takes a moment.
            r = now.looked(true, due + ms(8));
        }
        assert_eq!(looks, REPAINTS, "at once, and until every program has had its time");
        // A camera that was busy with others does not make up for what it has missed, but it looks at the end.
        let r = Repaint::new(start).looked(true, start + ms(1000)).unwrap();
        assert_eq!(r.due(), Some(start + ms(1100)));
        assert_eq!(r.looked(true, start + ms(5000)), None);
        // What cannot be seen is not looked at before something has moved.
        assert_eq!(r.looked(false, start).unwrap().due(), None);
        let once = Repaint::once(start);
        assert!(once.due() == Some(start + ONCE_MORE) && once.looked(true, start + ONCE_MORE).is_none());
    }

    unsafe extern "system" fn title(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            if msg == WM_PAINT {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                let brush = CreateSolidBrush(COLORREF(GetWindowLongPtrW(h, GWLP_USERDATA) as u32));
                FillRect(dc, &p.rcPaint, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(h, &p);
                return LRESULT(0);
            }
            DefWindowProcW(h, msg, wp, lp)
        }
    }

    /// How long the ground has the wrong colour after a title has got another one, on a small window of its own at the lower
    /// right that is there for some seconds:
    /// `cargo test --profile quick --lib -- --ignored --nocapture the_ground_follows`
    #[test]
    #[ignore = "opens a small window for some seconds"]
    fn the_ground_follows_a_title_from_light_to_dark() {
        use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_QUIET_TIME, SHQueryUserNotificationState};
        let state = unsafe { SHQueryUserNotificationState() };
        assert!(state.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS || s == QUNS_QUIET_TIME), "something fills the display: try again later");
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        window::register();
        let (light, dark) = (0xf4f0f2, 0x20201e);
        let h = unsafe {
            let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(title), hInstance: instance.into(), lpszClassName: w!("OrchardTitle"), ..Default::default() });
            let (x, y) = (GetSystemMetrics(SM_CXSCREEN) - 420, GetSystemMetrics(SM_CYSCREEN) - 330);
            let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("OrchardTitle"), w!("Orchard Test"), WS_POPUP, x, y, 360, 60, None, None, Some(instance.into()), None).unwrap();
            SetWindowLongPtrW(h, GWLP_USERDATA, light);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            h
        };
        let id = h.0 as isize;
        let mut k = Keeper::new(None, None);
        let mut g = Group::new(id, Lights { close: true, minimize: true, zoom: true, full: false }).unwrap();
        g.put_zone(Zone::new(100.0, 28.0));
        // The windows of this computer are not counted.
        (k.groups, k.front, k.stale) = (vec![g], id, false);
        // Until the ground is as dark or as light as this, or the time is over.
        let run = |k: &mut Keeper, is_dark: bool, most: f32| -> f32 {
            let start = Instant::now();
            while start.elapsed().as_secs_f32() < most && !k.groups[0].row.first().is_some_and(|p| (p[0] < 100) == is_dark) {
                let wait = k.step().min(20);
                unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                let told = k.camera.told.try_iter().collect();
                k.hear(told, window::take_events());
            }
            start.elapsed().as_secs_f32()
        };
        let paint = |colour: isize| unsafe {
            SetWindowLongPtrW(h, GWLP_USERDATA, colour);
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, false);
        };
        assert!(run(&mut k, false, 3.0) < 2.9, "it is never seen");
        // Its first looks are over.
        run(&mut k, true, 1.0);
        paint(dark);
        println!("nobody has said anything: right after {:.2} s", run(&mut k, true, 5.0));
        run(&mut k, false, 1.0);
        // Now all programs are told, and this one needs a while.
        let _ = unsafe { SendMessageW(k.groups[0].layer.hwnd, WM_SETTINGCHANGE, None, None) };
        run(&mut k, false, 0.7);
        paint(light);
        let late = run(&mut k, false, 5.0);
        println!("all have been told, painted 0.7 s later: right after {late:.2} s");
        drop(k);
        let _ = unsafe { DestroyWindow(h) };
        assert!(late < 0.45, "{late}");
    }

    /// What wakes the thread on this computer, and what that costs. Nothing is shown and no window is touched:
    /// `cargo test --profile quick --lib -- --ignored --nocapture what_the_circles_cost`
    #[test]
    #[ignore = "measures time"]
    fn what_the_circles_cost() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetThreadTimes};
        let ms = |all: [FILETIME; 2]| all.iter().map(|t| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64).sum::<u64>() as f64 / 10_000.0;
        let seconds = std::env::var("ORCHARD_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20u64);
        let (tell, told) = channel();
        window::register();
        let process = || {
            let mut t = [FILETIME::default(); 4];
            let [a, b, k, u] = &mut t;
            unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) }.unwrap();
            ms([t[2], t[3]])
        };
        trace::take();
        let noise = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "win::corner::tests::noise"]).env("ORCHARD_SECONDS", seconds.to_string()).stdout(std::process::Stdio::null()).spawn();
        let before = process();
        let work = std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            window::UNSEEN.set(true);
            tell.send(GetCurrentThreadId()).unwrap();
            Keeper::new(None, None).run();
            let mut t = [FILETIME::default(); 4];
            let [a, b, k, u] = &mut t;
            GetThreadTimes(GetCurrentThread(), a, b, k, u).unwrap();
            ms([t[2], t[3]])
        });
        let thread = told.recv().unwrap();
        std::thread::sleep(Duration::from_secs(seconds));
        unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        let own = work.join().unwrap();
        let all = process() - before;
        let _ = noise.map(|mut n| n.wait());
        let part = |t: f64| t / (seconds as f64 * 10.0);
        println!("in {seconds} s: the thread {own:.0} ms, {:.2} % of a core; the camera {:.0} ms, {:.2} %", part(own), all - own, part(all - own));
        print!("{}", trace::summary(&trace::take()));
    }

    /// What Windows tells everybody while the mouse moves and a program changes the parts of its window: for the test above,
    /// which starts this in a process of its own.
    #[test]
    #[ignore = "only makes noise"]
    fn noise() {
        let Some(seconds) = std::env::var("ORCHARD_SECONDS").ok().and_then(|s| s.parse().ok()) else { return };
        unsafe {
            // Neither of them is ever shown.
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!("noise"), WS_POPUP, 0, 0, 100, 100, None, None, None, None).unwrap();
            let part = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("part"), WS_CHILD, 0, 0, 10, 10, Some(h), None, None, None).unwrap();
            let start = Instant::now();
            for n in 0u32.. {
                if start.elapsed() > Duration::from_secs(seconds) {
                    break;
                }
                NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, h, if n % 2 == 0 { OBJID_CURSOR.0 } else { OBJID_WINDOW.0 }, 0);
                if n % 10 == 0 {
                    NotifyWinEvent(if n % 20 == 0 { EVENT_OBJECT_SHOW } else { EVENT_OBJECT_HIDE }, part, OBJID_WINDOW.0, 0);
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            let _ = DestroyWindow(h);
        }
    }

    #[test]
    #[ignore = "says what is on this computer"]
    fn where_windows_have_their_buttons() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        window::register();
        for w in apps::stacked(false).iter().filter(|w| !w.minimized) {
            // Never a title: only what is needed to know which program it is.
            let name = format!("{} {}", genie::program_of(w.hwnd).map_or(String::new(), |p| apps::stem(&p)), apps::class_of(hwnd(w.hwnd)));
            let Some(mut g) = lights_for(w.hwnd).and_then(|l| Group::new(w.hwnd, l)) else { println!("{name}: none for it"); continue };
            let told = g.told();
            let start = Instant::now();
            // Those of an Orchard that runs would lie on them.
            let look = |a: Area| window::capture(a.0, a.1, a.2, a.3);
            if let Some(a) = g.search() {
                g.found(corner::find(&look(a), a.2 as usize, g.k));
            }
            if let Some(a) = g.title() {
                g.colour(corner::ground_row(&look(a), a.2 as usize, g.k));
            }
            println!("{name}: Windows says {told:?}, seen {:?}, title {:?} in {:?}", g.zone, g.row.first(), start.elapsed());
        }
    }
}
