//! Windows of any program that are dragged to an edge of a display take up half or a quarter of it; when they are dragged
//! away they get their size back. Where that happens and how it looks is in `ui/snap.rs`.
//!
//! A thread of its own does it. It sleeps until Windows says that a window is being moved.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

use super::beat::Beat;
use super::window::{self, Layer};
use super::{genie, held, split};
use crate::gfx::canvas::{Canvas, Rect};
use crate::ui::full::Tile;
use crate::ui::snap::{self, Display, Frame, Glide, Release};

/// Sent to a window of Orchard's own finder that was let go in a place: the number is that of `code`.
pub const WM_PLACE: u32 = WM_APP + 5;
/// Sent to the thread when one of these windows is taken by its title.
const WM_CARRY: u32 = WM_APP + 1;
/// Sent to it when a window is to take a place, or to go on filling the display and back.
const WM_PUT: u32 = WM_APP + 2;
/// Sent to it when a photograph hides a window, which may go to its place then, or when there will be none.
const WM_VEILED: u32 = WM_APP + 3;
/// Sent to it when a window is to go to a place that is no tile, given as the corners of what is seen of it.
const WM_GLIDE: u32 = WM_APP + 6;
/// Sent to it when the strip of Stage Manager takes over a window that is being dragged.
const WM_LET_GO: u32 = WM_APP + 4;

/// How long a program gets to follow before it is asked again.
const PATIENCE: Duration = Duration::from_millis(60);
/// How long it gets for the last step.
const LAST: Duration = Duration::from_millis(140);
/// How long a program may take to stop moving a window by itself.
const TOO_LATE: Duration = Duration::from_millis(400);
/// How long to wait for the photograph of a window.
const VEIL: Duration = Duration::from_millis(500);

static THREAD: AtomicU32 = AtomicU32::new(0);

/// Works for as long as it is there.
pub struct Snap(u32);

impl Snap {
    /// With `hand` photographs of the windows glide into their places, and not the windows themselves.
    pub fn start(hand: Option<genie::Hand>) -> Option<Snap> {
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("snap".into())
            .spawn(move || unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let mut m = MSG::default();
                let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
                THREAD.store(GetCurrentThreadId(), SeqCst);
                let _ = tell.send(GetCurrentThreadId());
                Keeper { hand, ..Keeper::new() }.run();
                THREAD.store(0, SeqCst);
            })
            .ok()?;
        told.recv().ok().map(Snap)
    }
}

impl Drop for Snap {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// Orchard's own finder moves its windows without the help of Windows, so it says when it starts to.
pub fn carry(window: isize) {
    super::stage::pulled(window);
    let thread = THREAD.load(SeqCst);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, WM_CARRY, WPARAM(window as usize), LPARAM(0)) };
    }
}

/// Somebody else looks after a window from now on that is being dragged.
pub fn let_go(window: isize) {
    let thread = THREAD.load(SeqCst);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, WM_LET_GO, WPARAM(window as usize), LPARAM(0)) };
    }
}

/// Lets a window glide into a place; without one it fills the free part of its display, or goes back to where it was before.
/// `false` when nobody does that.
pub fn put(window: isize, tile: Option<Tile>) -> bool {
    let thread = THREAD.load(SeqCst);
    thread != 0 && unsafe { PostThreadMessageW(thread, WM_PUT, WPARAM(window as usize), LPARAM(tile.map_or(0, |t| code(t) as isize + 1))) }.is_ok()
}

/// Lets a window glide anywhere, to where these are the edges of what is seen of it. `false` when nobody does that.
pub fn glide(window: isize, to: RECT) -> bool {
    let thread = THREAD.load(SeqCst);
    thread != 0 && unsafe { PostThreadMessageW(thread, WM_GLIDE, WPARAM(window as usize), LPARAM(pack(to))) }.is_ok()
}

/// Four places on the desktop fit into one number: Windows itself keeps them within 16 bits each.
fn pack(r: RECT) -> isize {
    [r.left, r.top, r.right, r.bottom].iter().fold(0u64, |all, v| all << 16 | u64::from(*v as i16 as u16)) as isize
}

fn unpack(n: isize) -> RECT {
    let at = |i: u32| ((n as u64 >> (48 - 16 * i)) as u16 as i16) as i32;
    RECT { left: at(0), top: at(1), right: at(2), bottom: at(3) }
}

/// Says that a photograph lies over a window now, or that there will be none.
pub fn veiled(window: isize, there: bool) {
    let thread = THREAD.load(SeqCst);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, WM_VEILED, WPARAM(window as usize), LPARAM(there as isize)) };
    }
}

const TILES: [Tile; 9] = [Tile::Fill, Tile::Left, Tile::Right, Tile::Top, Tile::Bottom, Tile::TopLeft, Tile::TopRight, Tile::BottomLeft, Tile::BottomRight];

fn code(t: Tile) -> usize {
    TILES.iter().position(|a| *a == t).unwrap_or(0)
}

pub fn tile_of(code: usize) -> Option<Tile> {
    TILES.get(code).copied()
}

// ---- what Windows knows

thread_local! {
    static HEARD: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        HEARD.with_borrow_mut(|v| v.push((event, h.0 as isize)));
    }
}

pub(super) fn hwnd(id: isize) -> HWND {
    HWND(id as *mut _)
}

fn pointer() -> (f32, f32) {
    let p = super::cursor();
    (p.0 as f32, p.1 as f32)
}

/// Whether the button that drags is down.
fn is_held() -> bool {
    held(VK_LBUTTON)
}

pub(super) fn area(r: RECT) -> Rect {
    Rect::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

pub(super) fn whole_of(id: isize) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd(id), &mut r) }.ok().map(|_| r)
}

fn is_iconic(id: isize) -> bool {
    unsafe { IsIconic(hwnd(id)) }.as_bool()
}

/// The part of a window that is seen: without the invisible border by which it can be resized.
pub(super) fn frame_of(id: isize) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(hwnd(id), DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32) }.ok()?;
    Some(r)
}

/// How much larger a window is than what is seen of it, at each edge.
pub(super) type Border = [i32; 4];

pub(super) fn border_of(id: isize) -> Border {
    whole_of(id).zip(frame_of(id)).map_or([0; 4], |(w, f)| [f.left - w.left, f.top - w.top, w.right - f.right, w.bottom - f.bottom])
}

/// The window that is seen as `r`, in whole pixels.
pub(super) fn around(r: Rect, b: Border) -> RECT {
    let px = |v: f32| v.round() as i32;
    RECT { left: px(r.x) - b[0], top: px(r.y) - b[1], right: px(r.right()) + b[2], bottom: px(r.bottom()) + b[3] }
}

fn dpi_of(id: isize) -> f32 {
    unsafe { GetDpiForWindow(hwnd(id)) }.max(96) as f32
}

/// Asks for a place without waiting: a program that hangs must not hold up the others. Fails for programs that run as
/// administrator.
pub(super) fn ask(id: isize, r: RECT) -> bool {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
    unsafe { SetWindowPos(hwnd(id), None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags) }.is_ok()
}

/// The same place, or the nearest one at which a window can be taken by its title: the display that it was on may be gone, or
/// have fewer pixels now.
pub(super) fn within_reach(r: RECT) -> RECT {
    reached(area(r), &displays()).map_or(r, |r| around(r, [0; 4]))
}

/// `None` when nothing has to be done about a window: enough of its title is on one of the displays, or there is none.
fn reached(r: Rect, all: &[Display]) -> Option<Rect> {
    // So much of a title has to be seen, in points, and that high it is at least.
    let (part, high) = (80.0, 24.0);
    let seen = |d: &Display| {
        let w = r.right().min(d.whole.right()) - r.x.max(d.whole.x);
        let h = (r.y + high * d.k).min(d.whole.bottom()) - r.y.max(d.whole.y);
        w >= (part * d.k).min(r.w * 0.5) && h >= high * d.k * 0.5
    };
    if all.iter().any(seen) {
        return None;
    }
    let away = |d: &Display| (r.cx() - r.cx().clamp(d.whole.x, d.whole.right())).hypot(r.cy() - r.cy().clamp(d.whole.y, d.whole.bottom()));
    let room = all.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?.room;
    let (w, h) = (r.w.min(room.w), r.h.min(room.h));
    Some(Rect::new(r.x.clamp(room.x, room.right() - w), r.y.clamp(room.y, room.bottom() - h), w, h))
}

pub fn may_be_moved(id: isize) -> bool {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
    unsafe { SetWindowPos(hwnd(id), None, 0, 0, 0, 0, flags) }.is_ok()
}

/// Whether it is a window of its own whose size can be changed.
pub fn can_be_tiled(id: isize) -> bool {
    let h = hwnd(id);
    let style = WINDOW_STYLE(unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32);
    let root = unsafe { GetAncestor(h, GA_ROOT) };
    root == h && style.contains(WS_THICKFRAME) && !style.contains(WS_CHILD)
}

/// The smallest size that a program allows its window, of what is seen of it.
pub(super) fn least_of(id: isize) -> (f32, f32) {
    let mut m = MINMAXINFO::default();
    unsafe {
        (m.ptMinTrackSize.x, m.ptMinTrackSize.y) = (GetSystemMetrics(SM_CXMINTRACK), GetSystemMetrics(SM_CYMINTRACK));
        SendMessageTimeoutW(hwnd(id), WM_GETMINMAXINFO, WPARAM(0), LPARAM(&raw mut m as isize), SMTO_ABORTIFHUNG, 60, None);
    }
    let b = border_of(id);
    ((m.ptMinTrackSize.x - b[0] - b[2]).max(0) as f32, (m.ptMinTrackSize.y - b[1] - b[3]).max(0) as f32)
}

unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        if GetMonitorInfoW(m, &mut info).as_bool() {
            // EnumDisplayMonitors calls this only while `displays` waits for it: the list outlives the call.
            let all = &mut *(all.0 as *mut Vec<Display>);
            all.push(Display { whole: area(info.rcMonitor), room: area(info.rcWork), k: (x as f32 / 96.0).max(0.5), open: (false, false) });
        }
    }
    TRUE
}

fn displays() -> Vec<Display> {
    let mut all: Vec<Display> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut all as isize)) };
    let wholes: Vec<Rect> = all.iter().map(|d| d.whole).collect();
    for d in &mut all {
        let next = |x: f32, right: bool| wholes.iter().any(|w| (if right { w.x } else { w.right() }) == x && w.y < d.whole.bottom() && d.whole.y < w.bottom());
        d.open = (next(d.whole.x, false), next(d.whole.right(), true));
    }
    all
}

/// Whether a window got another size because an edge was pulled: then the edges across from it have not moved.
fn is_resized(from: &RECT, to: &RECT) -> bool {
    let same = (to.right - to.left, to.bottom - to.top) == (from.right - from.left, from.bottom - from.top);
    !same && (from.left == to.left || from.right == to.right) && (from.top == to.top || from.bottom == to.bottom)
}

pub(super) fn is_near(a: RECT, b: RECT) -> bool {
    [a.left - b.left, a.top - b.top, a.right - b.right, a.bottom - b.bottom].iter().all(|d| d.abs() <= 2)
}

// ---- the thread

/// What a window was before it got its place.
#[derive(Clone, Copy)]
struct Home {
    size: (f32, f32),
    /// The size is one for a display with this many dots to an inch.
    dpi: f32,
    place: RECT,
    /// Where it was then.
    was: RECT,
}

/// Who moves the window that is dragged.
enum Hold {
    /// It was taken, but nothing has happened yet.
    Waits,
    /// Its program.
    Program,
    /// The program was asked to stop, since then.
    Stops(Instant),
    /// This thread: only so can it get its size back on the way.
    Ours(Release),
    /// The finder.
    Finder,
    /// It has been let go, and the program has not finished yet.
    Let(Option<(Tile, Rect)>, Instant),
}

struct Carried {
    id: isize,
    hold: Hold,
    from: RECT,
    /// What was seen of it when it was taken.
    seen: RECT,
    pointer: (f32, f32),
    /// The home of a window that is taken out of its place.
    home: Option<Home>,
    can_be_tiled: bool,
    least: Option<(f32, f32)>,
    steps: Steps,
}

/// The places a window is asked to take, one after another. A slow program is not given the next one before it has taken the
/// last: else it would still be busy with all of them when everything is over.
pub(super) struct Steps {
    id: isize,
    border: Border,
    asked: Option<(RECT, Instant)>,
}

impl Steps {
    pub fn new(id: isize) -> Steps {
        Steps { id, border: border_of(id), asked: None }
    }

    /// Whether the last place was taken, or the program had time enough for it.
    pub fn is_free(&self) -> bool {
        self.asked.is_none_or(|(last, since)| whole_of(self.id) == Some(last) || since.elapsed() > PATIENCE)
    }

    /// How long ago it was asked last, and whether that was for this place.
    pub fn waits(&self, r: Rect) -> Option<(Duration, bool)> {
        self.asked.map(|(last, since)| (since.elapsed(), last == around(r, self.border)))
    }

    pub fn to(&mut self, r: Rect) {
        let next = around(r, self.border);
        let free = self.asked.is_none_or(|(last, since)| last != next && (whole_of(self.id) == Some(last) || since.elapsed() > PATIENCE));
        if free {
            ask(self.id, next);
            self.asked = Some((next, Instant::now()));
        }
    }
}

/// A window on its way into its place, or to its size.
struct Flight {
    steps: Steps,
    glide: Glide,
    tile: Option<(Tile, Rect)>,
    least: (f32, f32),
    home: Home,
    /// Since when it should be there, and how often it was asked after that.
    over: Option<(Instant, u8)>,
    /// Since when it waits for its photograph.
    veil: Option<Instant>,
}

struct Keeper {
    displays: Vec<Display>,
    carried: Option<Carried>,
    flights: Vec<Flight>,
    homes: HashMap<isize, Home>,
    /// Maximized windows that are to take a place, as soon as Windows has given them their size back.
    waiting: Vec<(isize, Tile, Instant)>,
    frame: Frame,
    layer: Option<Layer>,
    canvas: Canvas,
    drawn: Option<Rect>,
    hand: Option<genie::Hand>,
}

impl Keeper {
    fn new() -> Keeper {
        Keeper { displays: Vec::new(), carried: None, flights: Vec::new(), homes: HashMap::new(), waiting: Vec::new(), frame: Frame::default(), layer: None, canvas: Canvas::new(1, 1), drawn: None, hand: None }
    }

    fn run(mut self) {
        let hook = unsafe { SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        let (mut last, mut busy, mut beat) = (Instant::now(), false, Beat::new());
        'all: loop {
            unsafe {
                // Windows may have told something in the middle of the last step: then nothing wakes the thread for it.
                if !busy && HEARD.with_borrow(Vec::is_empty) {
                    let _ = WaitMessage();
                    last = Instant::now();
                }
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    match m.message {
                        WM_QUIT => break 'all,
                        WM_CARRY if m.hwnd.is_invalid() => self.take(m.wParam.0 as isize, true),
                        WM_VEILED if m.hwnd.is_invalid() => {
                            if let Some(f) = self.flights.iter_mut().find(|f| f.steps.id == m.wParam.0 as isize && f.veil.is_some()) {
                                f.unveil(m.lParam.0 != 0);
                            }
                        }
                        WM_GLIDE if m.hwnd.is_invalid() => self.send(m.wParam.0 as isize, unpack(m.lParam.0)),
                        WM_LET_GO if m.hwnd.is_invalid() => {
                            if self.carried.take_if(|c| c.id == m.wParam.0 as isize).is_some() {
                                self.frame.take();
                            }
                        }
                        WM_PUT if m.hwnd.is_invalid() => self.put(m.wParam.0 as isize, usize::try_from(m.lParam.0 - 1).ok().and_then(tile_of)),
                        _ => {
                            DispatchMessageW(&m);
                        }
                    }
                }
            }
            // The frame has nothing to say, but what happens to its window is written down for every layer.
            window::take_events();
            for (event, id) in HEARD.take() {
                if event == EVENT_SYSTEM_MOVESIZESTART { self.take(id, false) } else { self.has_ended(id) }
            }
            if !busy && self.carried.is_some() {
                beat = Beat::new();
            }
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            last = Instant::now();
            busy = self.step(dt);
            if busy {
                beat.wait();
                if let Some(rest) = Duration::from_millis(3).checked_sub(last.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        }
        let _ = unsafe { UnhookWinEvent(hook) };
    }

    /// A window is being moved or resized from now on.
    fn take(&mut self, id: isize, finder: bool) {
        // Split View looks after its two windows itself.
        if split::is_half(id) {
            return;
        }
        self.flights.retain(|f| f.steps.id != id);
        self.homes.retain(|h, _| unsafe { IsWindow(Some(hwnd(*h))) }.as_bool());
        let Some(from) = whole_of(id).filter(|_| is_held() && (finder || may_be_moved(id))) else { return };
        self.displays = displays();
        self.carried = Some(Carried {
            id,
            hold: Hold::Waits,
            from,
            seen: frame_of(id).unwrap_or(from),
            pointer: pointer(),
            home: self.homes.get(&id).copied().filter(|h| frame_of(id).is_some_and(|f| is_near(f, h.place))),
            can_be_tiled: finder || can_be_tiled(id),
            least: if finder { Some((0.0, 0.0)) } else { None },
            steps: Steps::new(id),
        });
        if finder && let Some(c) = &mut self.carried {
            c.hold = Hold::Finder;
        }
    }

    /// Its program does not move it any more.
    fn has_ended(&mut self, id: isize) {
        let Some(c) = self.carried.as_mut().filter(|c| c.id == id) else { return };
        match &c.hold {
            Hold::Stops(_) => {
                let Some(home) = c.home else { return self.carried = None };
                let size = home_size(&home, dpi_of(id));
                c.hold = Hold::Ours(Release::new(area(home.place), size, c.pointer));
            }
            // The button may be up and this thread has not seen it yet. If it is still down the user has thought better.
            Hold::Program if !is_held() => {
                let place = self.frame.take();
                self.settle(place);
            }
            Hold::Let(place, _) => {
                let place = *place;
                self.settle(place);
            }
            Hold::Ours(_) | Hold::Finder => {}
            Hold::Waits | Hold::Program => self.carried = None,
        }
    }

    /// The window that was dragged gets its place, or stays where it is.
    fn settle(&mut self, place: Option<(Tile, Rect)>) {
        let Some(c) = self.carried.take() else { return };
        let Some(seen) = frame_of(c.id) else { return };
        let size = ((seen.right - seen.left) as f32, (seen.bottom - seen.top) as f32);
        let home = c.home.unwrap_or(Home { size, dpi: dpi_of(c.id), place: seen, was: c.seen });
        self.homes.remove(&c.id);
        let goal = match (place, &c.hold) {
            (Some((_, r)), _) => r,
            (None, Hold::Ours(release)) => self.kept_below_bar(release.end(pointer())),
            _ => return,
        };
        let veil = place.and_then(|_| self.veil(c.id, seen, goal));
        self.flights.push(Flight {
            veil,
            steps: Steps::new(c.id),
            glide: Glide::new(area(seen), goal),
            tile: place.and_then(|(t, r)| Some((t, self.displays.iter().find(|d| d.whole.contains(r.cx(), r.cy()))?.room))),
            least: c.least.unwrap_or_default(),
            home,
            over: None,
        });
    }

    /// Somebody else has decided about a window: `tile`, or as much room as there is and back again.
    fn put(&mut self, id: isize, tile: Option<Tile>) {
        if self.carried.as_ref().is_some_and(|c| c.id == id) || split::is_half(id) || !may_be_moved(id) {
            return;
        }
        if unsafe { IsZoomed(hwnd(id)) }.as_bool() {
            let _ = unsafe { ShowWindowAsync(hwnd(id), SW_RESTORE) };
            self.waiting.extend(tile.map(|t| (id, t, Instant::now())));
            return;
        }
        let Some(seen) = frame_of(id).filter(|_| can_be_tiled(id)) else { return };
        // On its way it has a home already, and is as good as there.
        let flying = self.flights.iter().position(|f| f.steps.id == id).map(|i| self.flights.remove(i));
        let known = self.homes.remove(&id).filter(|h| is_near(seen, h.place));
        let (there, home) = match (&flying, known) {
            (Some(f), _) => (around(f.glide.goal(), [0; 4]), f.tile.is_some().then_some(f.home)),
            (None, h) => (seen, h),
        };
        self.displays = displays();
        let middle = |r: RECT| ((r.left + r.right) as f32 * 0.5, (r.top + r.bottom) as f32 * 0.5);
        let Some(d) = self.display_at(middle(there)).or(self.displays.first()).copied() else { return };
        let least = least_of(id);
        let full = Tile::Fill.rect(d.room, least);
        let back = home.filter(|_| tile.is_none() && is_near(there, around(full, [0; 4])));
        let home = home.unwrap_or(Home { size: ((seen.right - seen.left) as f32, (seen.bottom - seen.top) as f32), dpi: dpi_of(id), place: seen, was: seen });
        let tile = tile.unwrap_or(Tile::Fill);
        let goal = back.map_or_else(|| tile.rect(d.room, least), |h| area(within_reach(h.was)));
        let veil = self.veil(id, seen, goal);
        self.flights.push(Flight { steps: Steps::new(id), glide: Glide::new(area(seen), goal), tile: back.is_none().then_some((tile, d.room)), least, home, over: None, veil });
    }

    /// A window goes where somebody else wants it, without a place that is remembered.
    fn send(&mut self, id: isize, to: RECT) {
        let Some(seen) = frame_of(id).filter(|_| may_be_moved(id)) else { return };
        self.flights.retain(|f| f.steps.id != id);
        self.homes.remove(&id);
        let home = Home { size: (0.0, 0.0), dpi: dpi_of(id), place: seen, was: seen };
        let veil = self.veil(id, seen, area(to));
        self.flights.push(Flight { steps: Steps::new(id), glide: Glide::new(area(seen), area(to)), tile: None, least: (0.0, 0.0), home, over: None, veil });
    }

    /// Asks for a photograph of a window that is to glide in its stead.
    fn veil(&self, id: isize, seen: RECT, goal: Rect) -> Option<Instant> {
        let hand = self.hand.as_ref().filter(|_| genie::is_wanted())?;
        hand.send(genie::Ask::Stretch(id, seen, around(goal, [0; 4]))).then(Instant::now)
    }

    /// Goes on with those that were maximized.
    fn go_on(&mut self) {
        let (ready, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(|w| !unsafe { IsZoomed(hwnd(w.0)) }.as_bool());
        self.waiting = wait.into_iter().filter(|w| w.2.elapsed() < TOO_LATE).collect();
        ready.into_iter().for_each(|(id, tile, _)| self.put(id, Some(tile)));
    }

    fn display_at(&self, p: (f32, f32)) -> Option<&Display> {
        self.displays.iter().find(|d| d.whole.contains(p.0, p.1))
    }

    /// The title of a window never gets under the menu bar.
    fn kept_below_bar(&self, r: Rect) -> Rect {
        let top = self.display_at(pointer()).map_or(f32::MIN, |d| d.room.y);
        Rect { y: r.y.max(top), ..r }
    }

    /// Moves everything on. Returns whether there is more to do.
    fn step(&mut self, dt: f32) -> bool {
        self.go_on();
        let zone = self.follow(dt);
        let shown = self.drawn.is_some();
        self.frame.step(zone, dt);
        self.show_frame();
        if let (false, Some(_), Some(c), Some(h)) = (shown, self.drawn, &self.carried, &self.hand) {
            // It may be let go there any moment.
            h.send(genie::Ask::Hover(c.id));
        }
        // Without animations everything is there at once.
        let dt = if self.flights.is_empty() || genie::is_wanted() { dt } else { 10.0 };
        let homes = &mut self.homes;
        self.flights.retain_mut(|f| {
            let going = f.step(dt);
            if let (false, Some(_), Some(place)) = (going, f.tile, frame_of(f.steps.id)) {
                homes.insert(f.steps.id, Home { place, ..f.home });
            }
            going
        });
        self.carried.is_some() || !self.flights.is_empty() || !self.waiting.is_empty() || self.layer.is_some()
    }

    /// Looks after the window that is dragged. Returns the place at the pointer.
    fn follow(&mut self, dt: f32) -> Option<(Tile, Rect)> {
        let (p, down) = (pointer(), is_held());
        let c = self.carried.as_mut()?;
        // One that is minimized has only a small stub, and that must not be put anywhere.
        let Some(now) = whole_of(c.id).filter(|_| !is_iconic(c.id)) else {
            self.carried = None;
            return None;
        };
        match &mut c.hold {
            Hold::Waits => {
                if !down || is_resized(&c.from, &now) {
                    self.carried = None;
                } else if now != c.from {
                    if c.home.is_some() {
                        // Windows only tells once the pointer is on its way. The window has gone as far as the pointer
                        // since the button went down, so that says where it was then.
                        let title = 40.0 * dpi_of(c.id) / 96.0;
                        let (left, top) = ((now.left - c.from.left) as f32, (now.top - c.from.top) as f32);
                        c.pointer = (p.0 - left, (p.1 - top).clamp(c.from.top as f32, c.from.top as f32 + title));
                        let _ = unsafe { SendNotifyMessageW(hwnd(c.id), WM_CANCELMODE, WPARAM(0), LPARAM(0)) };
                        c.hold = Hold::Stops(Instant::now());
                    } else {
                        c.hold = Hold::Program;
                    }
                }
                return None;
            }
            Hold::Stops(since) => {
                // Some programs do not listen. Then it only gets another place, and no other size on the way.
                if since.elapsed() > TOO_LATE {
                    (c.hold, c.home) = (Hold::Program, None);
                }
                return None;
            }
            Hold::Let(_, since) => {
                if since.elapsed() > TOO_LATE {
                    self.carried = None;
                }
                return None;
            }
            Hold::Program if !down => {
                c.hold = Hold::Let(self.frame.take(), Instant::now());
                return None;
            }
            Hold::Finder if !down => {
                if let Some((tile, _)) = self.frame.take() {
                    let _ = unsafe { PostMessageW(Some(hwnd(c.id)), WM_PLACE, WPARAM(code(tile)), LPARAM(0)) };
                }
                self.carried = None;
                return None;
            }
            Hold::Ours(_) if !down => {
                let place = self.frame.take();
                self.settle(place);
                return None;
            }
            Hold::Ours(release) => {
                if let Some(h) = &c.home {
                    release.turn(home_size(h, dpi_of(c.id)));
                }
                release.step(dt);
                let r = release.rect(p);
                let top = self.displays.iter().find(|d| d.whole.contains(p.0, p.1)).map_or(f32::MIN, |d| d.room.y);
                c.steps.to(Rect { y: r.y.max(top), ..r });
            }
            Hold::Finder if (p.0 - c.pointer.0).abs() + (p.1 - c.pointer.1).abs() < 4.0 => return None,
            Hold::Program | Hold::Finder => {}
        }
        if !c.can_be_tiled {
            return None;
        }
        let d = self.displays.iter().find(|d| d.whole.contains(p.0, p.1))?;
        let tile = snap::zone(p, d)?;
        let least = *c.least.get_or_insert_with(|| least_of(c.id));
        Some((tile, tile.rect(d.room, least)))
    }

    fn show_frame(&mut self) {
        let Some(r) = self.frame.rect().filter(|_| self.frame.solid() > 0.0) else {
            // A picture of half a display is large: nothing is kept.
            if self.layer.take().is_some() {
                (self.canvas, self.drawn) = (Canvas::new(1, 1), None);
            }
            return;
        };
        if self.layer.is_none() {
            self.layer = Layer::new(w!("Orchard Frame")).inspect(Layer::let_clicks_through).ok();
        }
        let k = self.displays.iter().find(|d| d.whole.contains(r.cx(), r.cy())).map_or(1.0, |d| d.k);
        let Some(layer) = &mut self.layer else { return };
        layer.set_alpha((self.frame.solid() * 255.0) as u8);
        if self.drawn != Some(r) {
            self.drawn = Some(r);
            let win = snap::window(r, k);
            if (self.canvas.w, self.canvas.h) != (win.w as i32, win.h as i32) {
                self.canvas = Canvas::new(win.w as i32, win.h as i32);
            }
            snap::paint(&mut self.canvas, r, k);
            layer.show(&self.canvas, win.x as i32, win.y as i32);
        }
    }
}

/// The size a window had, for a display with other pixels.
fn home_size(h: &Home, dpi: f32) -> (f32, f32) {
    (h.size.0 * dpi / h.dpi, h.size.1 * dpi / h.dpi)
}

impl Flight {
    /// Returns whether it is still under way.
    /// The window goes to its place at once, behind the photograph, or step by step without one.
    fn unveil(&mut self, hidden: bool) {
        self.veil = None;
        let goal = self.glide.goal();
        let from = if hidden { goal } else { frame_of(self.steps.id).map_or(goal, area) };
        self.glide = Glide::new(from, goal);
    }

    fn step(&mut self, dt: f32) -> bool {
        // Minimized on its way it is asked for nothing any more: that would put a stub of it on the desktop.
        let Some(seen) = frame_of(self.steps.id).filter(|_| !is_iconic(self.steps.id)) else { return false };
        if let Some(since) = self.veil {
            if since.elapsed() < VEIL {
                return true;
            }
            self.unveil(false);
        }
        let going = self.glide.step(dt);
        self.steps.to(self.glide.rect());
        if going {
            return true;
        }
        let goal = self.glide.goal();
        if is_near(seen, around(goal, [0; 4])) {
            return false;
        }
        let (since, tries) = self.over.get_or_insert((Instant::now(), 0));
        if since.elapsed() < LAST {
            return true;
        }
        if *tries == 3 {
            return false;
        }
        (*since, *tries) = (Instant::now(), *tries + 1);
        // On another display its border may be another one. If that is not it, the program does not want to be so small.
        let border = border_of(self.steps.id);
        if border == self.steps.border
            && let Some((tile, room)) = self.tile
        {
            let (w, h) = ((seen.right - seen.left) as f32, (seen.bottom - seen.top) as f32);
            self.least = (if w > goal.w + 1.0 { w } else { self.least.0 }, if h > goal.h + 1.0 { h } else { self.least.1 });
            let r = tile.rect(room, self.least);
            self.glide = Glide::new(r, r);
        }
        (self.steps.border, self.steps.asked) = (border, None);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_window_that_is_pulled_at_an_edge_is_not_moved() {
        let from = r(100, 100, 900, 700);
        for (to, resized) in [
            (r(110, 105, 910, 705), false),
            (r(100, 100, 910, 700), true),
            (r(90, 100, 900, 700), true),
            (r(90, 90, 900, 700), true),
            (r(100, 100, 910, 710), true),
            // Out of the whole display it gets smaller around the pointer.
            (r(250, 103, 650, 403), false),
        ] {
            assert_eq!(is_resized(&from, &to), resized, "{to:?}");
        }
    }

    #[test]
    fn four_places_fit_into_a_number() {
        for p in [r(0, 0, 3840, 2160), r(-2560, -1440, -11, 2171), r(-32000, 5, 32000, -1)] {
            assert_eq!(unpack(pack(p)), p);
        }
    }

    #[test]
    fn whoever_has_swapped_the_buttons_drags_with_the_other_one() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RBUTTON};
        assert_eq!([VK_LBUTTON, VK_RBUTTON, VK_ESCAPE].map(super::super::swapped), [VK_RBUTTON, VK_LBUTTON, VK_ESCAPE]);
    }

    /// A window that nobody sees: it is hidden from the display.
    fn unseen() -> HWND {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("test"), WS_OVERLAPPEDWINDOW, 300, 200, 640, 480, None, None, None, None).unwrap();
            let on = BOOL(1);
            windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_CLOAK, (&raw const on).cast(), 4).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            h
        }
    }

    #[test]
    fn a_window_that_is_minimized_on_its_way_is_left_alone() {
        let h = unseen();
        let id = h.0 as isize;
        let goal = Rect::new(500.0, 300.0, 700.0, 500.0);
        let home = Home { size: (640.0, 480.0), dpi: 96.0, place: r(0, 0, 1, 1), was: r(0, 0, 1, 1) };
        let mut f = Flight { steps: Steps::new(id), glide: Glide::new(area(frame_of(id).unwrap()), goal), tile: None, least: (0.0, 0.0), home, over: None, veil: None };
        assert!(f.step(0.007));
        let _ = unsafe { ShowWindow(h, SW_SHOWMINNOACTIVE) };
        let stub = whole_of(id);
        std::thread::sleep(PATIENCE);
        assert!(!f.step(10.0) && whole_of(id) == stub, "its stub would lie on the desktop: {:?}", whole_of(id));
        let _ = unsafe { DestroyWindow(h) };
    }

    #[test]
    fn a_place_on_a_display_that_is_gone_is_moved_to_one_that_is_there() {
        let d = |x: f32, w: f32, h: f32| Display { whole: Rect::new(x, 0.0, w, h), room: Rect::new(x, 40.0, w, h - 160.0), k: 1.5, open: (false, false) };
        let all = [d(0.0, 1920.0, 1200.0), d(-1280.0, 1280.0, 1024.0)];
        let at = |x: f32, y: f32| Rect::new(x, y, 900.0, 600.0);
        // Wherever its title can be taken nothing is done, also when most of it is out of sight or it lies between two.
        for r in [at(300.0, 200.0), at(0.0, -11.0), at(1750.0, 1000.0), at(-2000.0, 500.0), at(-450.0, 10.0)] {
            assert_eq!(reached(r, &all), None, "{r:?}");
        }
        // The display to the right is gone, or the only one is smaller now.
        assert_eq!(reached(at(2500.0, 300.0), &all), Some(at(1020.0, 300.0)));
        assert_eq!(reached(at(1700.0, 1190.0), &all), Some(at(1020.0, 480.0)));
        assert_eq!(reached(at(-3000.0, -900.0), &all), Some(at(-1280.0, 40.0)));
        assert_eq!(reached(Rect::new(4000.0, 100.0, 3000.0, 1600.0), &all[..1]), Some(all[0].room));
        assert_eq!(reached(at(9000.0, 0.0), &[]), None, "without any display it stays");
    }

    #[test]
    fn a_place_keeps_its_number() {
        assert!(TILES.iter().all(|t| tile_of(code(*t)) == Some(*t)) && tile_of(TILES.len()).is_none());
    }

    #[test]
    fn a_window_is_asked_with_its_border() {
        assert_eq!(around(Rect::new(0.0, 39.0, 1920.0, 999.4), [10, 0, 10, 10]), r(-10, 39, 1930, 1048));
    }

    #[test]
    fn a_size_is_the_same_in_points_on_every_display() {
        let h = Home { size: (900.0, 600.0), dpi: 144.0, place: r(0, 0, 1, 1), was: r(0, 0, 1, 1) };
        assert_eq!(home_size(&h, 96.0), (600.0, 400.0));
    }

    #[test]
    #[ignore = "says what is on this computer"]
    fn what_displays_there_are() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        displays().iter().for_each(|d| println!("{d:?}"));
    }

    #[test]
    #[ignore = "measures time"]
    fn how_long_the_frame_takes() {
        let place = Rect::new(0.0, 39.0, 1920.0, 1999.0);
        let win = snap::window(place, 1.5);
        let mut c = Canvas::new(win.w as i32, win.h as i32);
        let t = Instant::now();
        (0..20).for_each(|_| snap::paint(&mut c, place, 1.5));
        println!("half of a 4K display: {:.2} ms", t.elapsed().as_secs_f32() * 50.0);
    }

    /// Opens windows of its own and lets them fill the display and go back: how often their size really changes meanwhile.
    /// `cargo test --profile quick --lib -- --ignored --nocapture how_smoothly_programs_change_their_size`
    #[test]
    #[ignore = "opens windows and measures time"]
    fn how_smoothly_programs_change_their_size() {
        use std::process::Command;
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        window::register();
        let genie = genie::Genie::start(crate::ui::genie::Effect::Genie, Vec::new());
        let _snap = Snap::start(genie.as_ref().map(genie::Genie::hand)).unwrap();
        let folder = std::env::temp_dir().join("orchard-zoom");
        std::fs::create_dir_all(&folder).unwrap();
        (0..60).for_each(|n| std::fs::write(folder.join(format!("Файл {n}.txt")), "x").unwrap());
        // The user goes on working: only a window that says itself that it is the one that was opened here is touched.
        let all = |class: &str, title: &str| super::super::apps::stacked(false).into_iter().filter(|w| w.title.contains(title) && super::super::apps::class_of(hwnd(w.hwnd)) == class).map(|w| w.hwnd).collect::<Vec<_>>();
        for (name, mut c, class, title) in [("the Explorer", { let mut c = Command::new("explorer.exe"); c.arg(&folder); c }, "CabinetWClass", "orchard-zoom"), ("Calculator", Command::new("calc.exe"), "ApplicationFrameWindow", "Кальк")] {
            let all = || all(class, title);
            let before = all();
            // They hand over to a program that runs already, and are gone.
            std::thread::spawn(move || c.status());
            let Some(id) = (0..80).find_map(|_| { std::thread::sleep(Duration::from_millis(50)); all().into_iter().find(|w| !before.contains(w)) }) else { println!("{name} did not open"); continue };
            std::thread::sleep(Duration::from_millis(1500));
            unsafe {
                let _ = ShowWindowAsync(hwnd(id), SW_SHOWNORMAL);
                std::thread::sleep(Duration::from_millis(400));
                let _ = SetWindowPos(hwnd(id), None, 500, 300, 1500, 1000, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            std::thread::sleep(Duration::from_millis(700));
            super::super::trace::take();
            for way in ["fills the display", "goes back"] {
                if let Some(g) = &genie {
                    // As when the pointer comes to the buttons.
                    g.send(genie::Ask::Hover(id));
                    std::thread::sleep(Duration::from_millis(250));
                }
                let (start, mut last, mut changes) = (Instant::now(), whole_of(id), Vec::new());
                put(id, None);
                while start.elapsed().as_millis() < 900 {
                    let now = whole_of(id);
                    if now != last {
                        changes.push(start.elapsed().as_secs_f32() * 1000.0);
                        last = now;
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
                let mut gaps: Vec<f32> = changes.windows(2).map(|w| w[1] - w[0]).collect();
                gaps.sort_by(f32::total_cmp);
                let at = |n: usize| gaps.get(gaps.len() * n / 100).copied().unwrap_or(0.0);
                println!("{name} {way}: {} sizes from {:.0} to {:.0} ms, between them half within {:.0} ms, 9 of 10 within {:.0}, longest {:.0}", changes.len(), changes.first().unwrap_or(&0.0), changes.last().unwrap_or(&0.0), at(50), at(90), gaps.last().unwrap_or(&0.0));
                std::thread::sleep(Duration::from_millis(500));
            }
            print!("{}", super::super::trace::summary(&super::super::trace::take()));
            let _ = unsafe { PostMessageW(Some(hwnd(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
