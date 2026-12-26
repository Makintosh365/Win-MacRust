//! Split View on Windows: two windows of any programs next to each other over all of a display. How the display is divided
//! and how everything moves is in `ui/split.rs`.
//!
//! Nothing is changed about the windows themselves: they only get other places, and keep their titles, because Windows
//! has no way to hide the title of a window of another program. Under them lies a black window of ours as large as the
//! display, over them the bar. While one comes to its half and the other one is chosen, a stage with live pictures of all
//! windows hides what the real ones do, as in Mission Control.
//!
//! A thread of its own does it, which sleeps as long as nothing happens to the two. Where the windows were before is also
//! in a file: after a crash the guard puts them back.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

use super::beat::Beat;
use super::mission::{self, Light, Source, Stage, Thumb, View, pixels};
use super::snap::{self, Steps, around, frame_of, hwnd, is_near, whole_of};
use super::window::{self, Event, Input};
use super::worker::Snapshot;
use super::{actions, apps, config, cursor, finder, full, genie, held, keys, stage, system};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::Backdrop;
use crate::gfx::text::Text;
use crate::ui::finder::LEAST;
use crate::ui::full::Tile;
use crate::ui::mission::Window;
use crate::ui::split::{Act, BLUR, Cut, Scene, Side, Way, paint_bar};

/// Sent to a window of Orchard's own finder that is to take the place in the two numbers, or to go back.
pub const WM_SEAT: u32 = WM_APP + 6;
pub const WM_UNSEAT: u32 = WM_APP + 7;
/// Sent to the thread: a window wants one half, or no longer.
const WM_BEGIN: u32 = WM_APP + 1;
const WM_LEAVE: u32 = WM_APP + 2;
/// Sent to it with the ground of two windows that are to be put away for a while, or shown again.
const WM_PARK: u32 = WM_APP + 3;
const WM_BRING: u32 = WM_APP + 4;

/// How long the picture of the desktop may take before it is done without all that.
const PATIENCE: Duration = Duration::from_millis(1200);
/// How long a program gets to take a place before it is asked again, and until it is taken as it is.
const LAST: Duration = Duration::from_millis(140);
const TOO_LATE: Duration = Duration::from_millis(1000);
/// How long the stage waits for the windows under it at the end.
const SETTLED: Duration = Duration::from_millis(900);
/// Pictures of the display for which it stays after that.
const COVER: u8 = 3;
/// After so long without the mouse somebody has moved a window for good.
const STRAYED: Duration = Duration::from_millis(120);
const ESCAPE_KEY: i32 = 1;

static THREAD: AtomicU32 = AtomicU32::new(0);
static PAIRS: Mutex<Vec<Pair>> = Mutex::new(Vec::new());

/// What the rest of Orchard has to know of two windows that share a display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pair {
    pub ground: isize,
    bar: isize,
    /// The left one and the right one; zero while it is not chosen yet.
    pub halves: [isize; 2],
    /// The one that was in front last.
    pub last: isize,
    /// They are on the desktop that is shown now.
    seen: bool,
    /// Both are minimized because the user has gone to the desktop. They come back together.
    pub parked: bool,
    /// The display they share.
    pub area: RECT,
}

fn pairs() -> MutexGuard<'static, Vec<Pair>> {
    PAIRS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn is_on() -> bool {
    THREAD.load(SeqCst) != 0
}

pub fn is_half(window: isize) -> bool {
    window != 0 && pairs().iter().any(|p| p.halves.contains(&window))
}

/// Whether the second window is being chosen somewhere.
pub fn is_choosing() -> bool {
    pairs().iter().any(|p| p.halves.contains(&0))
}

/// Whether it is one of the windows or the bar between them.
pub fn is_part(window: isize) -> bool {
    window != 0 && pairs().iter().any(|p| p.bar == window || p.halves.contains(&window))
}

/// The two windows that lie on a black ground.
pub fn on_ground(ground: isize) -> Option<[isize; 2]> {
    pairs().iter().find(|p| p.ground == ground && p.seen).map(|p| p.halves)
}

/// All that are complete.
pub fn all() -> Vec<Pair> {
    pairs().iter().filter(|p| !p.halves.contains(&0)).copied().collect()
}

fn tell(what: u32, window: isize, more: isize) -> bool {
    let thread = THREAD.load(SeqCst);
    thread != 0 && unsafe { PostThreadMessageW(thread, what, WPARAM(window as usize), LPARAM(more)) }.is_ok()
}

/// A window gets one half of its display, and another one can be chosen for the rest.
pub fn begin(window: isize, side: Side) -> bool {
    tell(WM_BEGIN, window, side as isize)
}

/// Both windows go back to where they were. `false` if this is none of two.
pub fn leave(window: isize) -> bool {
    is_half(window) && tell(WM_LEAVE, window, 0)
}

/// The two on this ground go back to where they were.
pub fn part(ground: isize) -> bool {
    let half = pairs().iter().find(|p| p.ground == ground).map(|p| p.halves[0]);
    half.is_some_and(leave)
}

/// Puts two windows that share a display away, as a full screen program is when the user goes to the desktop.
pub fn park(ground: isize) -> bool {
    tell(WM_PARK, ground, 0)
}

/// Brings them to the front.
pub fn bring(ground: isize) -> bool {
    tell(WM_BRING, ground, 0)
}

/// The edges of a rectangle in the two numbers of a message.
fn pack(r: RECT) -> (usize, isize) {
    let two = |a: i32, b: i32| u64::from(a as u32) | u64::from(b as u32) << 32;
    (two(r.left, r.top) as usize, two(r.right, r.bottom) as isize)
}

pub fn unpack(a: usize, b: isize) -> RECT {
    RECT { left: a as u32 as i32, top: (a as u64 >> 32) as i32, right: b as u32 as i32, bottom: (b as u64 >> 32) as i32 }
}

// ---- where windows were

/// Where a window was before it got its half.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Home {
    /// With its invisible border.
    rect: RECT,
    zoomed: bool,
}

fn process_of(id: isize) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd(id), Some(&mut pid)) };
    pid
}

/// How far the room for windows begins from the corner of the display: Windows counts from there where it remembers the
/// place of a window, except for tool windows.
fn work_offset(id: isize, r: &RECT) -> (i32, i32) {
    if WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) } as u32).contains(WS_EX_TOOLWINDOW) {
        return (0, 0);
    }
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let known = unsafe { GetMonitorInfoW(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool();
    if known { (m.rcWork.left - m.rcMonitor.left, m.rcWork.top - m.rcMonitor.top) } else { (0, 0) }
}

fn shifted(r: RECT, (x, y): (i32, i32)) -> RECT {
    RECT { left: r.left + x, top: r.top + y, right: r.right + x, bottom: r.bottom + y }
}

impl Home {
    fn of(id: isize) -> Option<Home> {
        if !unsafe { IsZoomed(hwnd(id)) }.as_bool() {
            return Some(Home { rect: whole_of(id)?, zoomed: false });
        }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe { GetWindowPlacement(hwnd(id), &mut p) }.ok()?;
        let r = p.rcNormalPosition;
        Some(Home { rect: shifted(r, work_offset(id, &r)), zoomed: true })
    }

    /// Sends a window back there at once, without waiting for its program. One that is minimized or fills the room for
    /// windows stays so and will be there later.
    fn give(&self, id: isize) {
        let (h, rect) = (hwnd(id), snap::within_reach(self.rect));
        unsafe {
            let (away, big) = (IsIconic(h).as_bool(), IsZoomed(h).as_bool());
            if away || big {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                if GetWindowPlacement(h, &mut p).is_err() {
                    return;
                }
                let (x, y) = work_offset(id, &rect);
                p.rcNormalPosition = shifted(rect, (-x, -y));
                p.flags = WPF_ASYNCWINDOWPLACEMENT;
                if away && self.zoomed {
                    p.flags |= WPF_RESTORETOMAXIMIZED;
                }
                p.showCmd = if away { SW_SHOWMINNOACTIVE.0 } else { SW_SHOWMAXIMIZED.0 } as u32;
                let _ = SetWindowPlacement(h, &p);
                return;
            }
            snap::ask(id, rect);
            // Maximized it would be seen again, although its program has hidden it.
            if self.zoomed && IsWindowVisible(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_MAXIMIZE);
            }
        }
    }

    fn line(&self, id: isize) -> String {
        let r = self.rect;
        format!("{id}\t{}\t{}\t{}\t{}\t{}\t{}\n", process_of(id), r.left, r.top, r.right, r.bottom, self.zoomed as u8)
    }
}

/// The windows in the file, with the process each of them belongs to.
fn read(text: &str) -> Vec<(isize, u32, Home)> {
    let line = |l: &str| {
        let v: Vec<i64> = l.split('\t').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
        let [id, pid, left, top, right, bottom, zoomed] = v[..] else { return None };
        let rect = RECT { left: left as i32, top: top as i32, right: right as i32, bottom: bottom as i32 };
        (right > left && bottom > top).then_some((id as isize, pid as u32, Home { rect, zoomed: zoomed != 0 }))
    };
    text.lines().filter_map(line).collect()
}

fn file() -> PathBuf {
    config::folder().join("split.txt")
}

/// Puts windows back that an Orchard has left in their halves when it ended in the middle of something.
pub fn restore_left() {
    restore_from(&file());
}

fn restore_from(file: &Path) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let _ = std::fs::remove_file(file);
    for (id, pid, home) in read(&text) {
        // A window with this number may be another one by now.
        if unsafe { IsWindow(Some(hwnd(id))) }.as_bool() && process_of(id) == pid {
            home.give(id);
        }
    }
}

/// Whether a window can take a half: one of its own that can get another size, of a program that listens to us.
fn fits(id: isize) -> bool {
    let h = hwnd(id);
    let on_top = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32).contains(WS_EX_TOPMOST);
    let free = finder::is_own(id) || snap::can_be_tiled(id) && snap::may_be_moved(id);
    free && !on_top && !unsafe { IsIconic(h) }.as_bool() && !full::is_stage(id) && apps::lights_of(h, false).zoom
}

fn least_of(id: isize, k: f32) -> f32 {
    if finder::is_own(id) { (LEAST.0 * k).ceil() } else { snap::least_of(id).0 }
}

// ---- windows of ours

const GROUND: PCWSTR = w!("OrchardSplit");
const BAR: PCWSTR = w!("OrchardSplitBar");

#[derive(Clone, Copy, Debug, PartialEq)]
enum Told {
    Down,
    Double,
    Up,
    Displays,
}

thread_local! {
    static TOLD: RefCell<Vec<(isize, Told)>> = const { RefCell::new(Vec::new()) };
    static HEARD: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
    /// What is painted on windows of ours.
    static PICTURES: RefCell<HashMap<isize, Canvas>> = RefCell::default();
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        HEARD.with_borrow_mut(|v| {
            if v.last() != Some(&(event, h.0 as isize)) {
                v.push((event, h.0 as isize));
            }
        });
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let id = h.0 as isize;
    let tell = |t: Told| TOLD.with(|v| v.try_borrow_mut().map(|mut v| v.push((id, t))).unwrap_or(()));
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe { SetCapture(h) };
            tell(if msg == WM_LBUTTONDOWN { Told::Down } else { Told::Double });
        }
        WM_LBUTTONUP => {
            tell(Told::Up);
            let _ = unsafe { ReleaseCapture() };
        }
        WM_CAPTURECHANGED => tell(Told::Up),
        WM_DISPLAYCHANGE | WM_DPICHANGED => tell(Told::Displays),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(h, &mut p);
                let drawn = PICTURES.with(|v| v.try_borrow().is_ok_and(|v| v.get(&id).is_some_and(|c| draw(dc, c))));
                if !drawn {
                    FillRect(dc, &p.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                }
                let _ = EndPaint(h, &p);
            }
        }
        // The ground and the bar go when their two windows do, and not by themselves.
        WM_CLOSE => {}
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

fn draw(dc: HDC, c: &Canvas) -> bool {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: c.w, biHeight: -c.h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    unsafe { SetDIBitsToDevice(dc, 0, 0, c.w as u32, c.h as u32, 0, 0, 0, c.h as u32, c.px.as_ptr().cast(), &info, DIB_RGB_COLORS) != 0 }
}

fn register() {
    unsafe {
        let instance = GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default();
        for (class, pointer) in [(GROUND, IDC_ARROW), (BAR, IDC_SIZEWE)] {
            RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: instance, hCursor: LoadCursorW(None, pointer).unwrap_or_default(), lpszClassName: class, ..Default::default() });
        }
    }
}

/// A solid window of ours. It takes neither the keyboard nor a place in the list of Alt and Tab.
struct Plain(HWND);

impl Plain {
    fn new(class: PCWSTR, r: RECT, picture: Option<Canvas>) -> Option<Plain> {
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Orchard Split View"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(instance.into()), None).ok()?;
            let on = TRUE;
            let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const on).cast(), size_of::<BOOL>() as u32);
            let p = Plain(h);
            if let Some(c) = picture {
                PICTURES.with_borrow_mut(|v| v.insert(p.id(), c));
            }
            Some(p)
        }
    }

    fn id(&self) -> isize {
        self.0.0 as isize
    }

    fn show(&self, on: bool) {
        let _ = unsafe { ShowWindow(self.0, if on { SW_SHOWNA } else { SW_HIDE }) };
    }

    fn put(&self, r: RECT) {
        let _ = unsafe { SetWindowPos(self.0, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        PICTURES.with(|v| v.try_borrow_mut().map(|mut v| v.remove(&self.id())).ok());
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// A black canvas with the handle.
fn bar_picture(bar: Rect, k: f32) -> Canvas {
    let mut c = Canvas::new(bar.w as i32, bar.h as i32);
    paint_bar(&mut c, k);
    c
}

// ---- the two windows

/// How far a window is with taking its half.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stand {
    There,
    Going,
    /// It does not get narrower than this.
    Wide(f32),
}

struct Half {
    id: isize,
    home: Home,
    own: bool,
    steps: Steps,
    /// Where it is to be, on the desktop, until it is there.
    goal: Option<Rect>,
    since: Instant,
    tries: u8,
}

impl Half {
    fn new(id: isize) -> Option<Half> {
        Some(Half { id, home: Home::of(id)?, own: finder::is_own(id), steps: Steps::new(id), goal: None, since: Instant::now(), tries: 0 })
    }

    fn send(&mut self, goal: Rect) {
        (self.goal, self.since, self.tries) = (Some(goal), Instant::now(), 0);
        if self.own {
            let (a, b) = pack(around(goal, [0; 4]));
            let _ = unsafe { PostMessageW(Some(hwnd(self.id)), WM_SEAT, WPARAM(a), LPARAM(b)) };
        } else if unsafe { IsZoomed(hwnd(self.id)) }.as_bool() {
            let _ = unsafe { ShowWindowAsync(hwnd(self.id), SW_RESTORE) };
        } else {
            // Also when it was asked for this place before: it may have been moved since.
            self.steps = Steps::new(self.id);
            self.steps.to(goal);
        }
    }

    /// Follows the bar: only as fast as the program can.
    fn follow(&mut self, goal: Rect) {
        if self.own {
            return self.send(goal);
        }
        (self.goal, self.since, self.tries) = (Some(goal), Instant::now(), 0);
        self.steps.to(goal);
    }

    fn is_free(&self) -> bool {
        self.own || self.steps.is_free()
    }

    fn step(&mut self) -> Stand {
        let Some(goal) = self.goal else { return Stand::There };
        let Some(seen) = frame_of(self.id) else { return Stand::There };
        if is_near(seen, around(goal, [0; 4])) {
            self.goal = None;
            return Stand::There;
        }
        if self.own || unsafe { IsZoomed(hwnd(self.id)) }.as_bool() {
            if self.since.elapsed() > TOO_LATE {
                self.goal = None;
            }
            return Stand::Going;
        }
        match self.steps.waits(goal) {
            Some((time, true)) if time < LAST => return Stand::Going,
            Some((_, true)) => {}
            // It is still busy with an earlier place, or was not asked at all yet.
            _ => {
                self.steps.to(goal);
                return Stand::Going;
            }
        }
        self.tries += 1;
        let width = (seen.right - seen.left) as f32;
        if width > goal.w + 2.0 && self.tries >= 2 {
            self.goal = None;
            return Stand::Wide(width);
        }
        if self.tries > 4 {
            self.goal = None;
            return Stand::There;
        }
        // Its border may be another one by now.
        self.steps = Steps::new(self.id);
        self.steps.to(goal);
        Stand::Going
    }

    /// Back to where it was, gliding there if that can be seen.
    fn go_home(&self, seen: bool) {
        if self.own {
            let _ = unsafe { PostMessageW(Some(hwnd(self.id)), WM_UNSEAT, WPARAM(0), LPARAM(0)) };
            return;
        }
        let plain = |id| unsafe { !IsIconic(hwnd(id)).as_bool() && !IsZoomed(hwnd(id)).as_bool() };
        if seen && !self.home.zoomed && plain(self.id) {
            let b = snap::border_of(self.id);
            let r = snap::within_reach(self.home.rect);
            if snap::glide(self.id, RECT { left: r.left + b[0], top: r.top + b[1], right: r.right - b[2], bottom: r.bottom - b[3] }) {
                return;
            }
        }
        self.home.give(self.id);
    }
}

struct Two {
    view: View,
    cut: Cut,
    ground: Plain,
    bar: Plain,
    halves: [Option<Half>; 2],
    last: isize,
    seen: bool,
    parked: bool,
    /// How far from the edge of the bar the pointer holds it.
    drag: Option<f32>,
    way: Option<Way>,
    /// Since when a window is not where it belongs, and how often that was so lately.
    stray: Option<Instant>,
    restless: (u8, Instant),
}

impl Two {
    fn new(view: View, cut: Cut) -> Option<Two> {
        let bar = cut.bar();
        let ground = Plain::new(GROUND, view.area, None)?;
        let place = around(bar.shift(view.area.left as f32, view.area.top as f32), [0; 4]);
        let bar = Plain::new(BAR, place, Some(bar_picture(bar, view.k)))?;
        Some(Two { view, cut, ground, bar, halves: [None, None], last: 0, seen: true, parked: false, drag: None, way: None, stray: None, restless: (0, Instant::now()) })
    }

    fn has(&self, id: isize) -> bool {
        self.halves.iter().flatten().any(|h| h.id == id)
    }

    fn told(&self) -> Pair {
        Pair { ground: self.ground.id(), bar: self.bar.id(), halves: [0, 1].map(|i| self.halves[i].as_ref().map_or(0, |h| h.id)), last: self.last, seen: self.seen, parked: self.parked, area: self.view.area }
    }

    fn place(&self, side: Side) -> Rect {
        self.cut.half(side).shift(self.view.area.left as f32, self.view.area.top as f32)
    }

    fn put_bar(&self) {
        self.bar.put(around(self.cut.bar().shift(self.view.area.left as f32, self.view.area.top as f32), [0; 4]));
    }

    /// Everything goes where the cut has it.
    fn lay(&mut self) {
        for side in Side::BOTH {
            let place = self.place(side);
            if let Some(h) = &mut self.halves[side as usize] {
                h.send(place);
            }
        }
        self.put_bar();
        self.stray = None;
    }

    /// One of them was brought to the front: the other one comes with it, then the ground, and the bar is above both.
    fn level(&self) {
        let quiet = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let top = hwnd(self.last);
        unsafe {
            // The ground first: the other window will come between them whenever its program gets to it.
            let _ = SetWindowPos(self.ground.0, Some(top), 0, 0, 0, 0, quiet);
            for h in self.halves.iter().flatten().filter(|h| h.id != self.last) {
                let _ = SetWindowPos(hwnd(h.id), Some(top), 0, 0, 0, 0, quiet | SWP_ASYNCWINDOWPOS);
            }
            let above = GetWindow(top, GW_HWNDPREV).unwrap_or_default();
            if above != self.bar.0 {
                let on_top = WINDOW_EX_STYLE(GetWindowLongPtrW(above, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST);
                let _ = SetWindowPos(self.bar.0, Some(if above.is_invalid() || on_top { HWND_TOP } else { above }), 0, 0, 0, 0, quiet);
            }
        }
    }

    fn show(&mut self, on: bool) {
        self.seen = on;
        self.ground.show(on);
        self.bar.show(on);
        if on {
            self.level();
        }
    }

    fn park(&mut self) {
        self.parked = true;
        self.show(false);
        for h in self.halves.iter().flatten() {
            // The one that is in front hands over to the next window.
            let how = if h.id == self.last { SW_MINIMIZE } else { SW_SHOWMINNOACTIVE };
            let _ = unsafe { ShowWindowAsync(hwnd(h.id), how) };
        }
    }

    fn unpark(&mut self) {
        self.parked = false;
        for h in self.halves.iter().flatten().filter(|h| unsafe { IsIconic(hwnd(h.id)) }.as_bool()) {
            let _ = unsafe { ShowWindowAsync(hwnd(h.id), if h.id == self.last { SW_RESTORE } else { SW_SHOWNOACTIVATE }) };
        }
        self.show(true);
        self.lay();
    }

    /// Whether a window of the two is on another desktop now.
    fn is_away(&self) -> bool {
        self.halves.iter().flatten().any(|h| {
            let mut cloaked = 0u32;
            let _ = unsafe { DwmGetWindowAttribute(hwnd(h.id), DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
            cloaked != 0
        })
    }

    fn step(&mut self, dt: f32) -> bool {
        let free = self.halves.iter().flatten().all(Half::is_free);
        if let Some(off) = self.drag {
            if !held(VK_LBUTTON) {
                self.drag = None;
                self.lay();
            } else if free && self.cut.drag((cursor().0 - self.view.area.left) as f32 - off) {
                self.follow();
            }
            return true;
        }
        if let Some(way) = &mut self.way {
            let (to, going) = way.step(dt);
            if !going {
                self.way = None;
                self.cut.drag(to);
                self.lay();
            } else if free && self.cut.drag(to) {
                self.follow();
            }
            return true;
        }
        let stands = [0, 1].map(|i| self.halves[i].as_mut().map_or(Stand::There, Half::step));
        for (side, stand) in Side::BOTH.into_iter().zip(stands) {
            if let Stand::Wide(w) = stand {
                let before = self.cut;
                self.cut.need(side, w);
                if self.cut.at() != before.at() {
                    self.lay();
                    return true;
                }
            }
        }
        stands.contains(&Stand::Going)
    }

    /// The bar and both windows take the next place together: on the recordings it stays behind the pointer as well.
    fn follow(&mut self) {
        for side in Side::BOTH {
            let place = self.place(side);
            if let Some(h) = &mut self.halves[side as usize] {
                h.follow(place);
            }
        }
        self.put_bar();
    }

    /// Whether one of them is somewhere else than it belongs, and which one.
    fn strayed(&self) -> Option<(Side, RECT)> {
        Side::BOTH.into_iter().find_map(|side| {
            let h = self.halves[side as usize].as_ref()?;
            let seen = frame_of(h.id).filter(|_| h.goal.is_none() && !unsafe { IsIconic(hwnd(h.id)) }.as_bool())?;
            let there = is_near(seen, around(self.place(side), [0; 4])) && !unsafe { IsZoomed(hwnd(h.id)) }.as_bool();
            (!there).then_some((side, seen))
        })
    }
}

// ---- the stage

/// A blurred picture is very small. Windows would show every pixel of it as a square.
fn enlarged((w, h, px): (usize, usize, Vec<[u8; 4]>), (to_w, to_h): (i32, i32)) -> Canvas {
    let small = image::RgbaImage::from_raw(w as u32, h as u32, px.into_flattened()).unwrap_or_default();
    let large = image::imageops::resize(&small, to_w.max(1) as u32, to_h.max(1) as u32, image::imageops::FilterType::Triangle);
    Canvas { w: to_w.max(1), h: to_h.max(1), px: large.pixels().map(|p| p.0).collect() }
}

/// A picture of ours on the stage.
struct Cover {
    _source: Source,
    thumb: Thumb,
    /// In pixels of the stage.
    area: Rect,
    /// It is there from the beginning, or comes and goes with the movement.
    solid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// For the picture of the desktop.
    Waiting(Instant),
    /// It is there; the real windows go to their places with the next picture.
    Fresh,
    Shown,
    /// One was chosen, since then.
    Taken(Instant),
    Covering(u8),
}

struct Open {
    ui: Scene,
    ground: isize,
    view: View,
    /// Which of the halves is still free, and what windows need that may take it.
    free: Side,
    least: HashMap<isize, f32>,
    /// The two that go home here.
    parting: Option<Two>,
    covers: Vec<Cover>,
    thumbs: Vec<(isize, Thumb)>,
    stage: Stage,
    light: Light,
    /// What lies above the stage.
    above: HWND,
    found: Receiver<Canvas>,
    state: State,
    /// Windows that may be in front meanwhile.
    fronts: [isize; 2],
    first: isize,
    escape: Option<keys::HotKey>,
    was_held: bool,
}

impl Open {
    fn new(ui: Scene, view: View, ground: isize, first: isize, free: Side, above: HWND) -> Option<Open> {
        let stage = Stage::new(view.area, above).ok()?;
        let (tell, found) = channel();
        let (id, thread) = (stage.hwnd.0 as isize, unsafe { GetCurrentThreadId() });
        std::thread::spawn(move || {
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            let small = mission::draw_desktop(hwnd(id), view.area, || {});
            let p = small.full();
            let blurred = Backdrop::new(p.w, p.h, &p.px, BLUR * view.k * p.w as f32 / view.size().0 as f32);
            let _ = tell.send(enlarged(blurred.picture(), (view.size().0 / 4, view.size().1 / 4)));
            let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        });
        Some(Open {
            ui,
            ground,
            view,
            free,
            least: HashMap::new(),
            parting: None,
            covers: Vec::new(),
            thumbs: Vec::new(),
            light: Light::new().ok()?,
            above,
            found,
            state: State::Waiting(Instant::now()),
            fronts: [first, unsafe { GetForegroundWindow() }.0 as isize],
            first,
            escape: None,
            was_held: held(VK_ESCAPE),
            stage,
        })
    }

    /// The blurred desktop for the free half, black for the other one, and the bar between them.
    fn lay_covers(&mut self, cut: &Cut, paper: Canvas) {
        let ((w, h), offers) = (self.view.size(), self.ui.is_offering());
        let whole = Rect::new(0.0, 0.0, w as f32, h as f32);
        let mut black = Canvas::new(16, 16);
        black.px.fill([0, 0, 0, 255]);
        let taken = cut.half(self.free.other());
        let mut all = Vec::new();
        if offers {
            all.push((paper, whole, false));
        }
        all.push((black, if offers { taken } else { whole }, false));
        all.push((bar_picture(cut.bar(), self.view.k), cut.bar(), offers));
        self.covers = all.into_iter().filter_map(|(c, area, solid)| {
            let source = Source::new(&c)?;
            Some(Cover { thumb: Thumb::new(self.stage.hwnd, source.id())?, _source: source, area, solid })
        }).collect();
        // What was registered last lies on top.
        let ids: Vec<isize> = self.ui.places().map(|p| p.0).collect();
        self.thumbs = ids.into_iter().rev().filter_map(|id| Some((id, Thumb::new(self.stage.hwnd, id)?))).collect();
    }

    fn place(&mut self) {
        let (k, whole) = (self.view.k, Rect::new(0.0, 0.0, self.view.size().0 as f32, self.view.size().1 as f32));
        // While everything goes back the bar fades with the rest.
        let fade = self.ui.cover();
        for c in &self.covers {
            c.thumb.put_within(c.area, whole, if c.solid && !self.ui.closing() { 1.0 } else { fade });
        }
        let places: Vec<(isize, Rect, f32)> = self.ui.places().collect();
        for (id, r, solid) in places {
            if !self.thumbs.iter().find(|t| t.0 == id).is_some_and(|t| t.1.put_within(pixels(r, k), whole, solid)) {
                self.ui.remove(id);
            }
        }
    }

    /// The pointer in points of the display, if it is on the stage.
    fn pointer(&self) -> Option<(f32, f32)> {
        let (x, y) = cursor();
        let on = unsafe { WindowFromPoint(POINT { x, y }) } == self.stage.hwnd;
        on.then(|| self.point(x, y))
    }

    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.view.area.left) as f32 / self.view.k, (y - self.view.area.top) as f32 / self.view.k)
    }
}

// ---- the thread

/// Works for as long as it is there. When it goes, all windows are back in their places.
pub struct Splits {
    thread: u32,
    done: Receiver<()>,
}

impl Splits {
    /// `dock` is the window of the Dock, under which everything stays. With `hand` minimized windows fly.
    pub fn start(dock: isize, hand: Option<genie::Hand>) -> Option<Splits> {
        Splits::start_with(dock, hand, file())
    }

    fn start_with(dock: isize, hand: Option<genie::Hand>, file: PathBuf) -> Option<Splits> {
        let (tell, told) = channel();
        let (end, done) = channel();
        std::thread::Builder::new()
            .name("split".into())
            .spawn(move || {
                unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                }
                window::register();
                register();
                let thread = unsafe { GetCurrentThreadId() };
                THREAD.store(thread, SeqCst);
                let _ = tell.send(thread);
                // Whatever is still in the file is older than this Orchard.
                restore_from(&file);
                Keeper::new(hwnd(dock), hand, file).run();
                THREAD.store(0, SeqCst);
                let _ = end.send(());
            })
            .ok()?;
        told.recv().ok().map(|thread| Splits { thread, done })
    }
}

impl Drop for Splits {
    fn drop(&mut self) {
        if unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
            let _ = self.done.recv_timeout(Duration::from_millis(1500));
        }
    }
}

struct Keeper {
    dock: HWND,
    hand: Option<genie::Hand>,
    file: PathBuf,
    text: Option<Text>,
    pairs: Vec<Two>,
    open: Option<Open>,
    /// Windows that are being minimized: only then can they be told where they will come back.
    away: Vec<(isize, Home, Instant)>,
    /// What Windows is asked to tell, only while there is somebody it could be about.
    hooks: Vec<HWINEVENTHOOK>,
    follow: Vec<(u32, HWINEVENTHOOK)>,
    /// For a test: a part of the desktop that stands for a display, and the windows that there are. The keyboard and the
    /// other windows are left alone then.
    trial: Option<(View, Vec<isize>)>,
}

impl Keeper {
    fn new(dock: HWND, hand: Option<genie::Hand>, file: PathBuf) -> Keeper {
        Keeper { dock, hand, file, text: None, pairs: Vec::new(), open: None, away: Vec::new(), hooks: Vec::new(), follow: Vec::new(), trial: None }
    }

    fn view_of(&self, id: isize) -> Option<View> {
        self.trial.as_ref().map(|t| t.0).or_else(|| View::of(hwnd(id)))
    }

    /// Under what the stage lies: the Dock, on whatever display that is.
    fn above(&self) -> HWND {
        if self.trial.is_none() { self.dock } else { HWND_TOPMOST }
    }

    /// The windows on a display, the one in front first, but not those that share it already.
    fn windows(&self, view: View) -> Vec<Window> {
        let mut all = match &self.trial {
            Some((_, ids)) => ids.iter().filter_map(|id| Some(Window { id: *id, home: view.within(frame_of(*id)?), title: format!("Окно {id}"), icon: None })).collect(),
            None => mission::windows_here(&Snapshot::default(), view),
        };
        all.retain(|w| !self.pairs.iter().any(|p| p.has(w.id)));
        all
    }

    fn run(mut self) {
        let (mut last, mut busy, mut beat) = (Instant::now(), false, None);
        'all: loop {
            unsafe {
                if !busy && HEARD.with_borrow(Vec::is_empty) && TOLD.with_borrow(Vec::is_empty) {
                    beat = None;
                    let rest = if self.pairs.iter().any(|p| p.stray.is_some()) || !self.away.is_empty() { 40 } else { INFINITE };
                    MsgWaitForMultipleObjectsEx(None, rest, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                    last = Instant::now();
                }
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    match m.message {
                        WM_QUIT => break 'all,
                        WM_BEGIN if m.hwnd.is_invalid() => self.begin(m.wParam.0 as isize, if m.lParam.0 == Side::Left as isize { Side::Left } else { Side::Right }),
                        WM_LEAVE if m.hwnd.is_invalid() => self.part(m.wParam.0 as isize),
                        WM_PARK if m.hwnd.is_invalid() => self.park(m.wParam.0 as isize),
                        WM_BRING if m.hwnd.is_invalid() => self.bring(m.wParam.0 as isize),
                        _ => {
                            let _ = DispatchMessageW(&m);
                        }
                    }
                }
            }
            for (event, id) in HEARD.take() {
                self.on(event, id);
            }
            for (id, what) in TOLD.take() {
                self.told(id, what);
            }
            for e in window::take_events() {
                self.staged(e);
            }
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            last = Instant::now();
            // Without animations everything is there at once.
            busy = self.step(if genie::is_wanted() { dt } else { 10.0 });
            if busy {
                beat.get_or_insert_with(Beat::new).wait();
                if let Some(rest) = Duration::from_millis(3).checked_sub(last.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        }
        self.end();
    }

    /// Everything goes back at once.
    fn end(&mut self) {
        self.open = None;
        for p in self.pairs.drain(..) {
            p.halves.iter().flatten().for_each(|h| h.go_home(false));
        }
        self.publish();
    }

    // ---- what others know

    /// Tells everybody which windows share a display now, and writes down where they were.
    fn publish(&mut self) {
        let new: Vec<Pair> = self.pairs.iter().map(Two::told).collect();
        if *pairs() != new {
            *pairs() = new;
            full::wake_watch();
            // Stage Manager lets go of them, or takes them back.
            stage::full_changed();
        }
        let text: String = self.pairs.iter().flat_map(|p| p.halves.iter().flatten()).filter(|h| !h.own).map(|h| h.home.line(h.id)).collect();
        if text.is_empty() {
            let _ = std::fs::remove_file(&self.file);
        } else {
            let _ = config::replace(&self.file, text.as_bytes());
        }
        self.listen();
    }

    fn listen(&mut self) {
        let hook = |a: u32, b: u32, thread: u32| unsafe { SetWinEventHook(a, b, None, Some(heard), 0, thread, WINEVENT_OUTOFCONTEXT) };
        if self.pairs.is_empty() {
            self.hooks.drain(..).chain(self.follow.drain(..).map(|f| f.1)).for_each(|h| {
                let _ = unsafe { UnhookWinEvent(h) };
            });
            return;
        }
        if self.hooks.is_empty() {
            let all = [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY), (EVENT_OBJECT_HIDE, EVENT_OBJECT_HIDE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)];
            self.hooks = all.iter().map(|(a, b)| hook(*a, *b, 0)).filter(|h| !h.is_invalid()).collect();
        }
        // The places of all windows would be told with every step of the mouse: only those of these programs are.
        let threads: Vec<u32> = self.pairs.iter().flat_map(|p| p.halves.iter().flatten()).map(|h| unsafe { GetWindowThreadProcessId(hwnd(h.id), None) }).collect();
        self.follow.retain(|(t, h)| threads.contains(t) || !unsafe { UnhookWinEvent(*h) }.as_bool());
        for t in threads {
            if t != 0 && !self.follow.iter().any(|f| f.0 == t) {
                let h = hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, t);
                self.follow.extend((!h.is_invalid()).then_some((t, h)));
            }
        }
    }

    // ---- what happens

    fn on(&mut self, event: u32, id: isize) {
        let Some(i) = self.pairs.iter().position(|p| p.has(id)) else { return };
        // While the stage is there it looks after its windows.
        let staged = self.open.as_ref().is_some_and(|o| o.ground == self.pairs[i].ground.id());
        match event {
            // The user has taken one of them out of the Dock: the other one belongs to it.
            EVENT_SYSTEM_MINIMIZEEND if self.pairs[i].parked => {
                self.pairs[i].last = id;
                self.pairs[i].unpark();
                self.publish();
            }
            _ if self.pairs[i].parked && event != EVENT_OBJECT_DESTROY => {}
            EVENT_SYSTEM_FOREGROUND if !staged => {
                self.pairs[i].last = id;
                self.pairs[i].level();
                self.publish();
            }
            EVENT_SYSTEM_MINIMIZESTART if !staged => self.dissolve(i, id),
            EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE if !staged => {
                if !unsafe { IsWindowVisible(hwnd(id)) }.as_bool() {
                    self.dissolve(i, id);
                }
            }
            EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED if !staged => {
                let on = !self.pairs[i].is_away();
                if on != self.pairs[i].seen {
                    self.pairs[i].show(on);
                    self.publish();
                }
            }
            EVENT_OBJECT_LOCATIONCHANGE if !staged => {
                let p = &mut self.pairs[i];
                // Where it is seen Windows knows only a moment later: that is looked at when it has come to rest.
                if p.drag.is_none() && p.way.is_none() {
                    p.stray = Some(Instant::now());
                }
            }
            _ => {}
        }
    }

    fn park(&mut self, ground: isize) {
        let free = self.open.is_none();
        if let Some(p) = self.pairs.iter_mut().find(|p| free && p.ground.id() == ground && !p.parked) {
            p.park();
            self.publish();
        }
    }

    fn bring(&mut self, ground: isize) {
        let Some(p) = self.pairs.iter_mut().find(|p| p.ground.id() == ground) else { return };
        if p.parked {
            p.unpark();
        }
        let last = p.last;
        self.publish();
        if self.trial.is_none() {
            actions::activate(&[last]);
        }
    }

    /// The mouse on the bar, and changes of the displays.
    fn told(&mut self, id: isize, what: Told) {
        if what == Told::Displays {
            return if self.trial.is_none() { self.follow_displays() };
        }
        let Some(p) = self.pairs.iter_mut().find(|p| p.bar.id() == id) else { return };
        match what {
            Told::Down if p.halves.iter().all(Option::is_some) => {
                p.way = None;
                p.drag = Some((cursor().0 - p.view.area.left) as f32 - p.cut.at());
            }
            Told::Double => {
                p.drag = None;
                p.way = Some(Way::new(p.cut.at(), p.cut.even()));
            }
            _ => {}
        }
    }

    /// Another size or scale: the windows go back at once, and Windows sees to it that they can be reached.
    fn follow_displays(&mut self) {
        let same = |v: &View, h: isize| View::of(hwnd(h)).is_some_and(|now| now == *v);
        if self.open.as_ref().is_some_and(|o| !same(&o.view, o.stage.hwnd.0 as isize)) {
            self.give_up();
        }
        for i in (0..self.pairs.len()).rev() {
            if !same(&self.pairs[i].view, self.pairs[i].ground.id()) {
                let p = self.pairs.remove(i);
                p.halves.iter().flatten().for_each(|h| h.go_home(false));
            }
        }
        self.publish();
    }

    /// One of two has gone somewhere else, was closed or minimized. The other one goes back to where it was.
    fn dissolve(&mut self, i: usize, gone: isize) {
        let p = self.pairs.remove(i);
        for h in p.halves.iter().flatten() {
            if h.id != gone {
                h.go_home(p.seen);
            } else if h.own {
                h.go_home(false);
            } else if unsafe { IsZoomed(hwnd(h.id)) }.as_bool() {
                h.home.give(h.id);
            } else if unsafe { IsWindow(Some(hwnd(h.id))) }.as_bool() {
                self.away.push((h.id, h.home, Instant::now()));
            }
        }
        drop(p);
        self.publish();
    }

    /// Those that are being minimized or hidden learn where they will come back.
    fn send_away(&mut self) {
        self.away.retain(|(id, home, since)| {
            if unsafe { IsIconic(hwnd(*id)).as_bool() || !IsWindowVisible(hwnd(*id)).as_bool() } {
                home.give(*id);
                if let Some(h) = &self.hand {
                    h.send(genie::Ask::Forget(*id));
                }
                return false;
            }
            since.elapsed() < TOO_LATE
        });
    }

    /// A window that was dragged into the other half changes places with that one. Anywhere else on the display it goes
    /// back to its half, and one that has left the display or fills it is let go.
    fn look_after_strays(&mut self) {
        // In a test the mouse belongs to somebody else.
        let pressed = self.trial.is_none() && (held(VK_LBUTTON) || held(VK_RBUTTON));
        for i in (0..self.pairs.len()).rev() {
            let p = &mut self.pairs[i];
            let Some(since) = p.stray else { continue };
            if pressed {
                p.stray = Some(Instant::now());
                continue;
            }
            if since.elapsed() < STRAYED {
                continue;
            }
            p.stray = None;
            let Some((side, seen)) = p.strayed() else { continue };
            let id = p.halves[side as usize].as_ref().map_or(0, |h| h.id);
            let a = p.view.area;
            let (x, y) = ((seen.left + seen.right) / 2, (seen.top + seen.bottom) / 2);
            let inside = (a.left..a.right).contains(&x) && (a.top..a.bottom).contains(&y);
            // A page that a browser shows on all of the display is on its own from then on.
            let whole = seen.left <= a.left && seen.top <= a.top && seen.right >= a.right && seen.bottom >= a.bottom;
            if !inside || whole || unsafe { IsZoomed(hwnd(id)) }.as_bool() {
                self.dissolve(i, id);
                continue;
            }
            // A program that insists is not argued with for ever.
            p.restless = if p.restless.1.elapsed() < Duration::from_secs(4) { (p.restless.0 + 1, p.restless.1) } else { (1, Instant::now()) };
            if p.restless.0 > 4 {
                continue;
            }
            let other = p.place(side.other());
            if other.contains(x as f32, y as f32) && p.halves.iter().all(Option::is_some) {
                p.halves.swap(0, 1);
                p.cut.swap();
                self.pairs[i].lay();
                self.publish();
            } else {
                p.lay();
            }
        }
    }

    // ---- the way into the halves

    fn begin(&mut self, id: isize, side: Side) {
        if self.open.is_some() || self.pairs.iter().any(|p| p.has(id)) {
            return;
        }
        if !self.offer(id, side) {
            // A window that cannot do that at least gets half of the desktop.
            snap::put(id, Some(if side == Side::Left { Tile::Left } else { Tile::Right }));
        }
    }

    /// The first window goes to its half, and the others are offered for the rest. `false` when that cannot be done.
    fn offer(&mut self, id: isize, side: Side) -> bool {
        let Some(view) = self.view_of(id).filter(|_| fits(id)) else { return false };
        let (w, h) = view.size();
        let mut cut = Cut::new((w as f32, h as f32), view.k);
        let first = least_of(id, view.k);
        cut.need(side, first);
        if cut.room_beside(first) < 100.0 * view.k {
            return false;
        }
        let (Some(mut two), Some(half)) = (Two::new(view, cut), Half::new(id)) else { return false };
        // It has to be in front: the menu may have been opened over one that is not.
        if self.trial.is_none() && unsafe { GetForegroundWindow() } != hwnd(id) {
            actions::activate(&[id]);
        }
        let mut windows = self.windows(view);
        if let Some(i) = windows.iter().position(|w| w.id == id) {
            let own = windows.remove(i);
            windows.insert(0, own);
        }
        let least: HashMap<isize, f32> = windows.iter().filter(|w| w.id != id && fits(w.id)).map(|w| (w.id, least_of(w.id, view.k))).filter(|l| l.1 <= cut.room_beside(first)).collect();
        let points = |r: Rect| r.scale(1.0 / view.k);
        let ui = Scene::choose(windows, view.points(), id, points(cut.half(side)), points(cut.half(side.other())), |w| least.contains_key(&w));
        let Some(mut open) = Open::new(ui, view, two.ground.id(), id, side.other(), self.above()) else { return false };
        open.least = least;
        if self.trial.is_none() {
            open.escape = keys::HotKey::new(open.stage.hwnd, ESCAPE_KEY, keys::ESCAPE);
        }
        two.halves[side as usize] = Some(half);
        two.last = id;
        self.pairs.push(two);
        self.open = Some(open);
        true
    }

    /// Two that share a display go back to where they were, where everybody can see it.
    fn part(&mut self, id: isize) {
        let Some(i) = self.pairs.iter().position(|p| p.has(id)).filter(|_| self.open.is_none()) else { return };
        let two = &self.pairs[i];
        let ([Some(a), Some(b)], true) = (&two.halves, two.seen && genie::is_wanted()) else {
            let p = self.pairs.remove(i);
            p.halves.iter().flatten().for_each(|h| h.go_home(false));
            return self.publish();
        };
        let view = two.view;
        let seat = |s: Side| two.cut.half(s).scale(1.0 / view.k);
        let mut windows = self.windows(view);
        let own = |h: &Half| Window { id: h.id, home: home_in(view, h), title: String::new(), icon: None };
        // The one that was in front lies on the other one, and both on the rest.
        let (top, low) = if two.last == b.id { (b, a) } else { (a, b) };
        windows.splice(0..0, [own(top), own(low)]);
        let ui = Scene::part(windows, view.points(), [(a.id, seat(Side::Left)), (b.id, seat(Side::Right))]);
        let first = two.last;
        match Open::new(ui, view, two.ground.id(), first, Side::Right, self.above()) {
            Some(o) => self.open = Some(o),
            None => {
                let p = self.pairs.remove(i);
                p.halves.iter().flatten().for_each(|h| h.go_home(false));
                self.publish();
            }
        }
    }

    /// The mouse and the keys on the stage.
    fn staged(&mut self, e: Event) {
        let Some(o) = &mut self.open else { return };
        let act = match e {
            Event::Mouse(window, input, x, y) if window == o.stage.hwnd.0 as isize => {
                let at = o.point(x, y);
                match input {
                    Input::LeftDown => {
                        o.ui.press(at);
                        None
                    }
                    Input::LeftUp => o.ui.release(at),
                    _ => None,
                }
            }
            Event::HotKey(ESCAPE_KEY) => Some(Act::Back),
            _ => None,
        };
        match act {
            Some(Act::Choose(id)) => self.take(id),
            Some(Act::Back) => self.go_back(),
            None => {}
        }
    }

    /// The other half has its window.
    fn take(&mut self, id: isize) {
        let Some(o) = &mut self.open else { return };
        let Some(two) = self.pairs.iter_mut().find(|p| p.ground.id() == o.ground) else { return };
        let Some(half) = Half::new(id).filter(|_| fits(id)) else { return self.go_back() };
        two.cut.need(o.free, o.least.get(&id).copied().unwrap_or(0.0));
        two.halves[o.free as usize] = Some(half);
        let seat = |s: Side| two.cut.half(s).scale(1.0 / o.view.k);
        o.ui.take(id, seat(o.free), seat(o.free.other()));
        // Its picture lies on all others from now on.
        if let Some(top) = Thumb::new(o.stage.hwnd, id) {
            let old = o.thumbs.iter().position(|t| t.0 == id).map(|i| o.thumbs.remove(i));
            o.thumbs.push((id, top));
            o.place();
            drop(old);
        }
        o.state = State::Taken(Instant::now());
        // First the file, then the windows: whatever happens, they find their way back.
        self.publish();
        if let Some(two) = self.pairs.iter_mut().find(|p| p.has(id)) {
            two.lay();
        }
    }

    /// Nobody was chosen: everything is as it was before.
    fn go_back(&mut self) {
        let Some(o) = self.open.as_mut().filter(|o| !o.ui.closing()) else { return };
        if matches!(o.state, State::Waiting(_)) {
            return self.give_up();
        }
        o.ui.close();
        let ground = o.ground;
        if let Some(i) = self.pairs.iter().position(|p| p.ground.id() == ground) {
            let mut two = self.pairs.remove(i);
            two.show(false);
            two.halves.iter().flatten().for_each(|h| h.go_home(false));
            if let Some(o) = &mut self.open {
                o.parting = Some(two);
            }
        }
        self.publish();
    }

    /// The same without a movement.
    fn give_up(&mut self) {
        let Some(o) = self.open.take() else { return };
        if let Some(i) = self.pairs.iter().position(|p| p.ground.id() == o.ground) {
            let two = self.pairs.remove(i);
            two.halves.iter().flatten().for_each(|h| h.go_home(false));
        }
        self.publish();
    }

    // ---- every picture

    fn step(&mut self, dt: f32) -> bool {
        self.send_away();
        self.look_after_strays();
        let mut busy = self.step_stage(dt);
        let staged = self.open.as_ref().map(|o| o.ground);
        for p in &mut self.pairs {
            // Before the stage hides it no window moves.
            let hidden = staged == Some(p.ground.id()) && self.open.as_ref().is_some_and(|o| matches!(o.state, State::Waiting(_) | State::Fresh));
            busy |= !hidden && p.step(dt);
        }
        busy
    }

    fn step_stage(&mut self, dt: f32) -> bool {
        let Some(o) = &mut self.open else { return false };
        let held_now = held(VK_ESCAPE);
        let escape = held_now && !std::mem::replace(&mut o.was_held, held_now) && o.escape.is_none();
        match o.state {
            State::Waiting(since) => {
                let Some(two) = self.pairs.iter().find(|p| p.ground.id() == o.ground) else {
                    self.open = None;
                    return true;
                };
                if let Ok(paper) = o.found.try_recv() {
                    let cut = two.cut;
                    o.lay_covers(&cut, paper);
                    o.place();
                    o.stage.reveal();
                    o.state = State::Fresh;
                } else if since.elapsed() > PATIENCE {
                    self.give_up();
                }
                return true;
            }
            State::Fresh => {
                o.state = State::Shown;
                self.hide_behind();
                return true;
            }
            State::Covering(0) => {
                // By now the program of the chosen one has come to the front, wherever that was asked for.
                let ground = o.ground;
                self.open = None;
                self.look_after(ground);
                return true;
            }
            State::Covering(left) => {
                o.state = State::Covering(left - 1);
                return true;
            }
            State::Shown | State::Taken(_) => {}
        }
        // Windows that are gone are gone here too.
        let lost: Vec<isize> = o.thumbs.iter().map(|t| t.0).filter(|id| unsafe { !IsWindowVisible(hwnd(*id)).as_bool() || IsIconic(hwnd(*id)).as_bool() }).collect();
        o.thumbs.retain(|t| !lost.contains(&t.0));
        lost.iter().for_each(|id| o.ui.remove(*id));
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let somewhere_else = self.trial.is_none() && front != 0 && !o.fronts.contains(&front) && matches!(o.state, State::Shown) && !o.ui.closing();
        if !o.ui.closing() && (lost.contains(&o.first) || somewhere_else || escape) {
            self.go_back();
            return true;
        }
        let at = o.pointer();
        o.ui.point(at);
        let moved = o.ui.step(dt);
        if moved.windows || !lost.is_empty() {
            o.place();
        }
        if moved.lit || moved.windows {
            let (lit, text) = (o.ui.lit().map(|l| l.1), self.text.get_or_insert_with(Text::new));
            let caption = o.ui.caption(text);
            o.light.show(o.view, lit, caption, o.above, text, system::dark());
        }
        if o.ui.done() {
            self.finish();
        } else if o.ui.gone() {
            let there = |h: &Half| h.home.zoomed || h.own || whole_of(h.id).is_none_or(|r| is_near(r, h.home.rect));
            let State::Taken(since) = o.state else {
                // From now on it only waits for the windows under it.
                o.state = State::Taken(Instant::now());
                return true;
            };
            if o.parting.as_ref().is_none_or(|p| p.halves.iter().flatten().all(there)) || since.elapsed() > LAST * 3 {
                o.state = State::Covering(1);
            }
        }
        true
    }

    /// The stage is gone. What happened to one of the two while it was there was heard by nobody.
    fn look_after(&mut self, ground: isize) {
        let Some(i) = self.pairs.iter().position(|p| p.ground.id() == ground) else { return };
        let gone = |h: &&Half| unsafe { !IsWindowVisible(hwnd(h.id)).as_bool() || IsIconic(hwnd(h.id)).as_bool() };
        if let Some(id) = self.pairs[i].halves.iter().flatten().find(gone).map(|h| h.id) {
            return self.dissolve(i, id);
        }
        self.pairs[i].level();
        self.pairs[i].stray = Some(Instant::now());
    }

    /// Everything is hidden by the stage: the real windows go where their pictures are going.
    fn hide_behind(&mut self) {
        let Some(o) = &mut self.open else { return };
        let Some(i) = self.pairs.iter().position(|p| p.ground.id() == o.ground) else { return };
        if o.ui.closing() {
            let mut two = self.pairs.remove(i);
            two.show(false);
            two.halves.iter().flatten().for_each(|h| h.go_home(false));
            o.parting = Some(two);
            return self.publish();
        }
        self.publish();
        let two = &mut self.pairs[i];
        two.show(true);
        two.lay();
    }

    /// Both pictures are in their halves. As soon as the windows are there as well the stage goes.
    fn finish(&mut self) {
        let Some(o) = &mut self.open else { return };
        let Some(two) = self.pairs.iter_mut().find(|p| p.ground.id() == o.ground) else { return self.give_up() };
        let State::Taken(since) = o.state else { return };
        if two.halves.iter().flatten().any(|h| h.goal.is_some()) && since.elapsed() < SETTLED {
            return;
        }
        let new = two.halves[o.free as usize].as_ref().map_or(0, |h| h.id);
        two.last = new;
        if self.trial.is_none() {
            actions::activate(&[new]);
        }
        if unsafe { GetForegroundWindow() } != hwnd(new) {
            // Windows may refuse to give it the keyboard. It has to lie above the others all the same.
            let _ = unsafe { SetWindowPos(hwnd(new), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
        }
        two.level();
        o.state = State::Covering(COVER);
        self.publish();
    }
}

/// Where a window will be seen at home, in points of its display.
fn home_in(view: View, h: &Half) -> Rect {
    let r = h.home.rect;
    if h.home.zoomed {
        // It fills the room for windows again.
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = unsafe { GetMonitorInfoW(MonitorFromRect(&view.area, MONITOR_DEFAULTTONEAREST), &mut m) };
        return view.within(m.rcWork);
    }
    let b = snap::border_of(h.id);
    view.within(RECT { left: r.left + b[0], top: r.top + b[1], right: r.right - b[2], bottom: r.bottom - b[3] })
}

#[cfg(test)]
mod tests;
