//! Full screen on Windows: which window fills a display, whether it may be disturbed there, and what brings the menu bar
//! and the Dock back over it. Every display is judged on its own.
//!
//! A thread of its own keeps watch, so that neither the Dock nor the worker has to: Windows wakes it when the window in
//! front has changed its place, and with every step of the mouse only while a film or a page fills a display, or while
//! the Dock can be called to another one.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Input::{GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices};
use windows::Win32::UI::Shell::{QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use super::{Desk, apps, behind, finder, held, split};
use crate::ui::bar;
use crate::ui::displays::{self, Call, Display, Push, Side};
use crate::ui::full::{BOTTOM_WAIT, Edge, Ground, Guest, Seen, TOP_WAIT};
use crate::ui::side::Side as DockSide;

/// How far below the bar and above the Dock the pointer may go before they leave, in points.
const ROOM: f32 = 8.0;
/// The buttons in the title row of the finder come down with the bar: on the way to them the bar stays.
const TITLE_ROOM: f32 = 52.0;
/// A mouse can report a thousand times a second. This is often enough to see that it is at an edge.
const NAP: Duration = Duration::from_millis(12);
/// For whatever Windows does not tell.
const LOOK_AGAIN: u32 = 1500;

/// A display and what fills it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stage {
    display: Display,
    /// The window that does, or zero.
    window: isize,
    /// Whether that is known to be no game, and whether it is known to want the display for itself.
    calm: bool,
    alone: bool,
}

/// All displays on which Orchard is.
static STAGES: Mutex<Vec<Stage>> = Mutex::new(Vec::new());
/// The bar or the Dock hides over the desktop too: then the pointer is looked after there as well.
static DESKTOP: AtomicBool = AtomicBool::new(false);
/// The windows of Orchard's own finder that fill a display or are on their way there.
static OWN: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// The display the Dock is on, as long as it can go to others, and the one it was called to.
static DOCK: AtomicIsize = AtomicIsize::new(0);
static CALLED: AtomicIsize = AtomicIsize::new(0);
/// The edge at which the Dock stands.
static EDGE: Mutex<Side> = Mutex::new(Side::Bottom);
/// The thread that keeps watch.
static WATCH: AtomicU32 = AtomicU32::new(0);

/// Nobody holds one of these for longer than it takes to copy a few numbers.
fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A copy of them all. The room for it is there before the lock is taken: a request for memory may have to wait, and the
/// thread that hears the keys must not wait for the lock then.
fn stages() -> Vec<Stage> {
    let mut all = Vec::with_capacity(16);
    all.extend_from_slice(&lock(&STAGES));
    all
}

fn on(display: isize) -> Option<Stage> {
    lock(&STAGES).iter().find(|s| s.display.id == display).copied()
}

/// The window that fills a display, or zero.
pub fn stage_on(display: isize) -> isize {
    on(display).map_or(0, |s| s.window)
}

/// Whether a window fills the display it is on.
pub fn is_stage(window: isize) -> bool {
    window != 0 && lock(&STAGES).iter().any(|s| s.window == window)
}

/// Whether Orchard may come between what fills a display and the user, when it is asked to: not with games.
pub fn may_be_left(display: isize) -> bool {
    on(display).is_none_or(|s| s.window == 0 || s.calm && !s.alone)
}

/// These are the displays from now on.
pub fn set_displays(all: &[Display]) {
    let mut new = Vec::with_capacity(all.len());
    let mut stages = lock(&STAGES);
    new.extend(all.iter().map(|d| stages.iter().find(|s| s.display == *d).copied().unwrap_or(Stage { display: *d, window: 0, calm: false, alone: false })));
    std::mem::swap(&mut *stages, &mut new);
    drop(stages);
    wake_watch();
}

/// The Dock is on this display and can be called to another one, or stays where it is. It stands at this edge.
pub fn set_dock(display: Option<isize>, side: Side) {
    let new = display.unwrap_or(0);
    let turned = std::mem::replace(&mut *lock(&EDGE), side) != side;
    if DOCK.swap(new, SeqCst) != new || turned {
        wake_watch();
    }
}

/// The display the Dock was called to since the last time this was asked.
pub fn take_call() -> Option<isize> {
    Some(CALLED.swap(0, SeqCst)).filter(|d| *d != 0)
}

/// Whether a game or something else that wants its display for itself is in front. Until that is known it may be one.
pub fn is_left_alone() -> bool {
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    front != 0 && lock(&STAGES).iter().any(|s| s.window == front && (!s.calm || s.alone))
}

/// Whether a game or a film that is shown to others has this display for itself.
pub fn is_alone_on(display: isize) -> bool {
    lock(&STAGES).iter().any(|s| s.display.id == display && s.window != 0 && s.alone)
}

pub(super) fn wake_watch() {
    let thread = WATCH.load(SeqCst);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(1), LPARAM(0)) };
    }
}

/// Whether the pointer at an edge is to be told also while nothing fills the display.
pub fn listen_on_desktop(on: bool) {
    if DESKTOP.swap(on, SeqCst) != on {
        wake_watch();
    }
}

/// A window of the finder fills its display from now on.
pub fn enter_own(window: isize) {
    let mut own = lock(&OWN);
    own.retain(|w| *w != window);
    own.push(window);
    drop(own);
    wake_watch();
}

pub fn leave_own(window: isize) {
    let mut own = lock(&OWN);
    let before = own.len();
    own.retain(|w| *w != window);
    let left = own.len() != before;
    drop(own);
    if left {
        wake_watch();
    }
}

// ---- which window it is

fn area(d: &Display) -> RECT {
    RECT { left: d.origin.0, top: d.origin.1, right: d.right(), bottom: d.bottom() }
}

fn display_of(h: HWND) -> isize {
    unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY) }.0 as isize
}

fn rect_of(h: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}

fn process_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

fn style_of(h: HWND) -> (WINDOW_STYLE, WINDOW_EX_STYLE) {
    unsafe { (WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32), WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32)) }
}

/// What the shell itself puts over everything for a moment: Start, the search, Alt and Tab, Task View.
pub fn is_shell(class: &str) -> bool {
    matches!(class, "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow" | "MultitaskingViewFrame" | "ForegroundStaging" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

pub fn is_desktop(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW")
}

/// Whether a rectangle has all of a display in it. A maximized window with a frame is as large where nothing keeps an
/// edge of the display free, but its frame sticks out on all sides.
fn covers(r: &RECT, display: &RECT, framed: bool) -> bool {
    let all = r.left <= display.left && r.top <= display.top && r.right >= display.right && r.bottom >= display.bottom;
    all && !(framed && r.left < display.left && r.top < display.top)
}

fn fills(h: HWND, display: &Display) -> bool {
    unsafe {
        if h.is_invalid() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return false;
        }
        if process_of(h) == GetCurrentProcessId() {
            return lock(&OWN).contains(&(h.0 as isize)) && display_of(h) == display.id;
        }
        let framed = IsZoomed(h).as_bool() && style_of(h).0.contains(WS_THICKFRAME);
        if !covers(&rect_of(h), &area(display), framed) {
            return false;
        }
        let class = apps::class_of(h);
        !is_shell(&class) && !is_desktop(&class)
    }
}

/// Whether a small window belongs to one that fills the display: a question or a list of files does not end full screen.
fn belongs_to(small: HWND, large: HWND) -> bool {
    let root = |h: HWND| unsafe { GetAncestor(h, GA_ROOTOWNER) };
    let aside = || {
        let owned = unsafe { GetWindow(small, GW_OWNER) }.is_ok_and(|o| !o.is_invalid());
        owned || style_of(small).1.contains(WS_EX_TOOLWINDOW) || apps::class_of(small) == "#32770"
    };
    root(small) == root(large) || process_of(small) == process_of(large) && aside()
}

unsafe extern "system" fn collect(h: HWND, all: LPARAM) -> BOOL {
    // EnumWindows calls this only while `windows` waits for it: the list outlives the call.
    unsafe { (*(all.0 as *mut Vec<HWND>)).push(h) };
    TRUE
}

/// All windows that are not hidden, from the highest to the lowest.
fn windows() -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    all.retain(|h| unsafe { IsWindowVisible(*h) }.as_bool());
    all
}

/// The window that fills a display and is what the user sees there. It does not have to be the one in front: that may be
/// on another display, or belong to it. `all` are the windows, once somebody has asked for them.
fn find_stage(display: &Display, front: HWND, all: &mut Option<Vec<HWND>>) -> isize {
    if fills(front, display) {
        return front.0 as isize;
    }
    let mut above: Vec<HWND> = Vec::new();
    for &h in all.get_or_insert_with(windows).iter() {
        if split::is_part(h.0 as isize) {
            continue;
        }
        // Two windows in Split View fill it together, with a black window of ours under them.
        if let Some(two) = split::on_ground(h.0 as isize).filter(|_| covers(&rect_of(h), &area(display), false)) {
            let own = |a: &HWND| two.iter().any(|t| belongs_to(*a, HWND(*t as *mut _)));
            return if above.iter().all(own) { h.0 as isize } else { 0 };
        }
        let class = apps::class_of(h);
        if is_desktop(&class) && covers(&rect_of(h), &area(display), false) {
            // Everything has been put away to see the desktop, or there is nothing more. A click on the wallpaper of
            // another display does not bring it up here.
            return 0;
        }
        // A small window that always lies on top is not what is being looked at, unless it is in front.
        if is_shell(&class) || !behind::hides_the_wallpaper(h) || h != front && style_of(h).1.contains(WS_EX_TOPMOST) && !fills(h, display) {
            continue;
        }
        if fills(h, display) {
            return if above.iter().all(|a| belongs_to(*a, h)) { h.0 as isize } else { 0 };
        }
        let r = rect_of(h);
        if r.right - r.left > 1 && r.bottom - r.top > 1 && display_of(h) == display.id {
            above.push(h);
        }
        if above.len() > 40 {
            return 0;
        }
    }
    0
}

/// Whether a window reaches into the upper so many rows of a display.
fn is_something_under(display: &Display, depth: i32) -> bool {
    let (left, top, right, bottom) = Side::Top.strip(display, depth);
    windows().into_iter().any(|h| {
        let r = rect_of(h);
        r.top < bottom && r.bottom > top && r.left < right && r.right > left && !unsafe { IsIconic(h) }.as_bool() && !is_shell(&apps::class_of(h)) && behind::hides_the_wallpaper(h)
    })
}

// ---- who is left alone

/// The program a window belongs to, by its path in small letters. A Store app has its window in a frame of Windows.
fn program_of(h: HWND) -> Option<String> {
    let mut pid = process_of(h);
    unsafe {
        if apps::class_of(h) == "ApplicationFrameWindow"
            && let Ok(core) = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), PCWSTR::null())
        {
            pid = process_of(core);
        }
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        named.ok().map(|_| String::from_utf16_lossy(&buf[..len as usize]).to_lowercase())
    }
}

/// The programs Windows takes for games: it keeps this list for its game bar.
fn known_games() -> Vec<String> {
    let mut games = Vec::new();
    let mut all = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), None, KEY_READ, &mut all).is_err() {
            return games;
        }
        for i in 0..4000 {
            let mut name = [0u16; 128];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(all, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let mut path = [0u16; 1024];
            let mut size = size_of_val(&path) as u32;
            if RegGetValueW(all, PCWSTR(name.as_ptr()), w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(path.as_mut_ptr().cast()), Some(&mut size)).is_ok() {
                let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
                games.push(String::from_utf16_lossy(&path[..end]).to_lowercase());
            }
        }
        let _ = RegCloseKey(all);
    }
    games
}

/// Where the stores for games put them.
const STORES: [&str; 6] = ["\\steamapps\\common\\", "\\xboxgames\\", "\\epic games\\", "\\riot games\\", "\\gog games\\", "\\gog galaxy\\games\\"];

fn is_game_path(path: &str, known: &[String]) -> bool {
    known.iter().any(|g| g == path) || STORES.iter().any(|s| path.contains(s))
}

/// Whether a window may be one of a game. It reads the registry, which takes a few milliseconds.
fn may_be_game(h: HWND) -> bool {
    if process_of(h) == unsafe { GetCurrentProcessId() } {
        return false;
    }
    has_display_alone() || program_of(h).is_none_or(|p| is_game_path(&p, &known_games()))
}

/// Whether the user has told Windows that something is being presented.
fn presents() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_PRESENTATION_MODE)
}

fn has_display_alone() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Whether a picture of the pointer is one of those of Windows.
fn is_common_pointer(c: HCURSOR) -> bool {
    let all = [IDC_ARROW, IDC_IBEAM, IDC_HAND, IDC_CROSS, IDC_WAIT, IDC_APPSTARTING, IDC_SIZEALL, IDC_SIZENS, IDC_SIZEWE, IDC_SIZENWSE, IDC_SIZENESW, IDC_NO, IDC_UPARROW, IDC_HELP];
    all.iter().any(|id| unsafe { LoadCursorW(None, *id) }.is_ok_and(|own| own == c))
}

/// What can be said of the program at the moment in which the pointer waits at an edge.
fn guest(calm: bool) -> Guest {
    // The pointer of the user may be hidden at this moment, which is not what a test is about.
    #[cfg(test)]
    if super::window::UNSEEN.get() {
        return Guest { game: !calm, ..Guest::default() };
    }
    unsafe {
        let mut p = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        let seen = GetCursorInfo(&mut p).is_ok();
        let mut clip = RECT::default();
        let at = |i| GetSystemMetrics(i);
        let (x, y) = (at(SM_XVIRTUALSCREEN), at(SM_YVIRTUALSCREEN));
        let whole = RECT { left: x, top: y, right: x + at(SM_CXVIRTUALSCREEN), bottom: y + at(SM_CYVIRTUALSCREEN) };
        let clipped = GetClipCursor(&mut clip).is_ok() && (clip.left > whole.left || clip.top > whole.top || clip.right < whole.right || clip.bottom < whole.bottom);
        let state = SHQueryUserNotificationState();
        Guest {
            game: !calm,
            alone: state.as_ref().is_ok_and(|s| *s == QUNS_RUNNING_D3D_FULL_SCREEN),
            presents: state.is_ok_and(|s| s == QUNS_PRESENTATION_MODE),
            pointer_hidden: !seen || p.flags.0 & CURSOR_SHOWING.0 == 0,
            pointer_confined: clipped,
            pointer_own: !is_common_pointer(p.hCursor),
        }
    }
}

// ---- the watch

thread_local! {
    /// Something happened to a window since the last look.
    static STIRRED: Cell<bool> = const { Cell::new(true) };
}

unsafe extern "system" fn stirred(_: HWINEVENTHOOK, _: u32, _: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        STIRRED.set(true);
    }
}

unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 && (h == unsafe { GetForegroundWindow() } || is_stage(h.0 as isize)) {
        STIRRED.set(true);
    }
}

/// Listens to the places of the windows of one thread: that of the whole desktop would come with every step of the mouse.
struct Follow(HWINEVENTHOOK, u32);

impl Follow {
    fn new(thread: u32) -> Option<Follow> {
        let hook = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(moved), 0, thread, WINEVENT_OUTOFCONTEXT) };
        (thread != 0 && !hook.is_invalid()).then_some(Follow(hook, thread))
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

fn mouse(flags: windows::Win32::UI::Input::RAWINPUTDEVICE_FLAGS, target: HWND) -> bool {
    // The mouse, as it is known to every program that asks for raw input.
    let device = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: target };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

/// While it is there, every step of the mouse wakes this thread, wherever the pointer is.
struct Ears;

impl Ears {
    fn new(window: HWND) -> Option<Ears> {
        mouse(RIDEV_INPUTSINK, window).then_some(Ears)
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        mouse(RIDEV_REMOVE, HWND::default());
    }
}

/// What the mouse says in one of its reports about pushing against this edge.
fn push_of(report: LPARAM, side: Side) -> Push {
    let mut r = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    unsafe {
        // Reports of the mouse always fit into the structure.
        if GetRawInputData(HRAWINPUT(report.0 as *mut _), RID_INPUT, Some((&raw mut r).cast()), &mut size, size_of::<RAWINPUTHEADER>() as u32) == u32::MAX {
            return Push::default();
        }
        let mouse = r.data.mouse;
        let only_place = mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0;
        let by = match side {
            Side::Top => -mouse.lLastY,
            Side::Bottom => mouse.lLastY,
            Side::Left => -mouse.lLastX,
            Side::Right => mouse.lLastX,
        };
        Push { by: if only_place { 0 } else { by }, only_place }
    }
}

/// The edge of one of these displays the pointer is at: which display, and whether it is the upper one, where the bar is.
/// The other one is that of the Dock.
fn edge_at(p: (i32, i32), all: &[Display], dock: Side) -> Option<(isize, bool)> {
    let d = &all[displays::at(all, p)?];
    let top = Side::Top.touches(d, p);
    (top || dock.touches(d, p)).then_some((d.id, top))
}

/// The displays at whose edges the pointer has to be looked after: those with a film or a page on them, and the others if
/// the bar hides over the desktop too.
fn heard_on(stages: &[Stage], desktop: bool) -> Vec<Display> {
    stages.iter().filter(|s| if s.window == 0 { desktop } else { s.calm }).map(|s| s.display).collect()
}

/// Whether the mouse is not to be listened to at all: a game is being played, on whichever display.
fn is_playing(stages: &[Stage], front: isize) -> bool {
    stages.iter().any(|s| s.window == front && front != 0 && !s.calm)
}

/// Starts the thread. It wakes `dock`, the window of the Dock, when something else fills a display, when the pointer comes
/// to an edge of that and when the Dock is called to another display.
pub fn start(dock: isize) {
    // What the user is looking at would change the outcome of a test.
    if cfg!(test) {
        return;
    }
    std::thread::Builder::new().name("full".into()).spawn(move || unsafe { watch(HWND(dock as *mut _)) }).ok();
}

unsafe fn watch(dock: HWND) {
    let wake = || unsafe { PostMessageW(Some(dock), WM_NULL, WPARAM(0), LPARAM(0)) }.is_ok();
    let mut m = MSG::default();
    let ear = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        WATCH.store(GetCurrentThreadId(), SeqCst);
        for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
            SetWinEventHook(a, b, None, Some(stirred), 0, 0, WINEVENT_OUTOFCONTEXT);
        }
        // Raw input goes to a window; this one is never seen.
        CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap_or_default()
    };
    let (mut follow, mut ears): (Option<Follow>, Option<Ears>) = (None, None);
    let (mut looked, mut at_edge) = (Instant::now(), None);
    // The displays at whose edges something happens, those the Dock can be called to, and whether it is being called.
    let (mut heard, mut all, mut call, mut calling) = (Vec::new(), Vec::new(), Call::default(), false);
    let start = Instant::now();
    loop {
        unsafe {
            let (mut asked, mut push) = (false, Push::default());
            let side = *lock(&EDGE);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    return;
                }
                asked |= m.message == WM_NULL && m.wParam.0 == 1;
                if calling && m.message == WM_INPUT {
                    let p = push_of(m.lParam, side);
                    push = Push { by: push.by.saturating_add(p.by), only_place: push.only_place | p.only_place };
                }
                DispatchMessageW(&m);
            }
            let waited = looked.elapsed() > Duration::from_millis(LOOK_AGAIN as u64);
            if STIRRED.replace(false) | asked | waited {
                looked = Instant::now();
                let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
                if follow.as_ref().map_or(0, |f| f.1) != front {
                    follow = Follow::new(front);
                }
                if !look_at_stages(&wake) {
                    return;
                }
                let stages = stages();
                let playing = is_playing(&stages, GetForegroundWindow().0 as isize);
                heard = if playing { Vec::new() } else { heard_on(&stages, DESKTOP.load(SeqCst)) };
                all = if playing || DOCK.load(SeqCst) == 0 { Vec::new() } else { stages.iter().map(|s| s.display).collect() };
                let listen = !heard.is_empty() || all.len() > 1;
                if listen != ears.is_some() {
                    (ears, at_edge) = (if listen { Ears::new(ear) } else { None }, None);
                }
            }
            if ears.is_some() {
                // While something waits or is there the Dock follows the pointer by itself.
                let mut look = |push: Push| {
                    let p = super::cursor();
                    let now = edge_at(p, &heard, side);
                    let mut there = std::mem::replace(&mut at_edge, now) == now || wake();
                    let to = displays::stopped(&all, side, p).filter(|i| displays::may_stand(&all, side, *i)).map(|i| all[i].id).filter(|d| *d != DOCK.load(SeqCst));
                    calling = to.is_some();
                    // Something in the window that is pulled to the very end is no call, nor does it end in one.
                    let push = if held(VK_LBUTTON) || held(VK_RBUTTON) { Push::default() } else { push };
                    if call.step(start.elapsed().as_secs_f64(), to, push)
                        && let Some(d) = to.and_then(on)
                        && (d.window == 0 || d.calm && !guest(true).is_left_alone())
                    {
                        CALLED.store(d.display.id, SeqCst);
                        there &= wake();
                    }
                    there
                };
                if !look(push) {
                    return;
                }
                // Between two looks only something else than the mouse is heard.
                let rest = QUEUE_STATUS_FLAGS(QS_ALLINPUT.0 & !QS_RAWINPUT.0);
                if MsgWaitForMultipleObjectsEx(None, NAP.as_millis() as u32, rest, MWMO_INPUTAVAILABLE) != WAIT_TIMEOUT {
                    continue;
                }
                // The mouse is heard a little before the pointer has moved: its last step would be missed.
                if !look(Push::default()) {
                    return;
                }
            }
            MsgWaitForMultipleObjectsEx(None, LOOK_AGAIN, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

/// Finds out what fills each display now. `false` when nobody listens any more.
fn look_at_stages(wake: &impl Fn() -> bool) -> bool {
    let (front, mut all) = (unsafe { GetForegroundWindow() }, None);
    let before = stages();
    // A display may be gone by the time its window is known.
    let set = |d: &Display, new: (isize, bool, bool)| {
        if let Some(s) = lock(&STAGES).iter_mut().find(|s| s.display == *d) {
            (s.window, s.calm, s.alone) = new;
        }
    };
    for s in before {
        let now = find_stage(&s.display, front, &mut all);
        if now == s.window {
            continue;
        }
        set(&s.display, (now, false, false));
        super::stage::full_changed();
        if !wake() {
            return false;
        }
        if now != 0 {
            let game = may_be_game(HWND(now as *mut _));
            set(&s.display, (now, !game, game || presents()));
            wake();
        }
    }
    true
}

// ---- the bar and the Dock

/// What the Dock knows of full screen on its display.
pub struct Host {
    stage: isize,
    bottom: Edge,
}

impl Host {
    pub fn new(dock: isize) -> Host {
        start(dock);
        Host { stage: 0, bottom: Edge::new(BOTTOM_WAIT) }
    }

    /// Whether the edge has to be looked after in every frame.
    pub fn is_busy(&self) -> bool {
        self.expects_dock()
    }

    /// Whether the Dock is about to come: what is behind it is looked at before it is there.
    pub fn expects_dock(&self) -> bool {
        self.bottom.waits() || self.bottom.is_open()
    }

    /// The Dock was called to this display. Over a film, or if it `hides`, it is there at once: the pointer has waited for
    /// it already.
    pub fn arrive(&mut self, display: isize, hides: bool) {
        self.stage = stage_on(display);
        if self.stage == 0 && !hides { self.bottom.shut() } else { self.bottom.open() }
    }
}

/// What a menu bar knows of full screen on its display.
pub struct Over {
    stage: isize,
    top: Edge,
    ground: Ground,
    /// What the finder was told last.
    told: i32,
}

impl Default for Over {
    fn default() -> Over {
        Over { stage: 0, top: Edge::new(TOP_WAIT), ground: Ground::default(), told: 0 }
    }
}

impl Over {
    pub fn is_busy(&self) -> bool {
        self.top.waits() || self.top.is_open()
    }
}

impl Desk {
    /// Whether something fills the display that is worked on. With Spotlight in front of a game or a film that is still
    /// there.
    fn is_filled(&self, stage: isize) -> bool {
        // In the overview the desktop is there, until the program that fills the display comes back.
        if self.displays.is_here(self.displays.mission) && self.mission.as_ref().is_some_and(|m| !m.leads_to_full()) {
            return false;
        }
        self.spotlight.over_fullscreen().filter(|_| self.displays.is_here(self.displays.spotlight)).unwrap_or(stage != 0)
    }

    /// What the pointer does at the edge of the Dock, on the display of that.
    fn dock_seen(&self, d: &Display, pointer: (i32, i32)) -> Seen {
        let (at, brink) = (self.point(pointer.0, pointer.1), self.dock.brink());
        let near = match self.dock.side() {
            DockSide::Left => at.0 < brink + ROOM,
            DockSide::Bottom => at.1 >= brink - ROOM,
            DockSide::Right => at.0 >= brink - ROOM,
        };
        let of_dock = self.menu.is_some() && self.bar.open.is_none() && self.center.is_none() || self.tiles.waits();
        let held_there = self.pressed.is_some() || self.dock.carries() || self.dock.is_pulled() || self.dock.has_guest() || self.spread.is_some();
        Seen { touched: Side::from(self.dock.side()).touches(d, pointer), over: d.has(pointer) && near || self.dock.covers(at.0, at.1), used: of_dock || held_there, pulling: false }
    }

    /// Whether the Dock is to be away because of what fills its display, or because it hides everywhere.
    pub(super) fn follow_dock(&mut self, pointer: (i32, i32), dt: f32) -> bool {
        let d = self.display();
        let stage = stage_on(d.id);
        let full = self.is_filled(stage);
        if stage != self.full.stage {
            self.full.stage = stage;
            self.full.bottom.shut();
            if stage != 0 { self.close_menu_here() } else { self.dock_layer.raise() }
        }
        if !full && !self.settings.dock_hide {
            return false;
        }
        let seen = self.dock_seen(&d, pointer);
        if !full {
            // Something that is carried to the edge brings the Dock here too: it may be meant for that.
            return !self.full.bottom.step(seen, dt, || true);
        }
        let seen = Seen { pulling: held(VK_LBUTTON) || held(VK_RBUTTON), ..seen };
        !self.full.bottom.step(seen, dt, || !guest(on(d.id).is_some_and(|s| s.calm)).is_left_alone())
    }

    /// Whether the menu bar in hand is to be away because of what fills its display, or because it hides everywhere.
    pub(super) fn follow_bar(&mut self, pointer: (i32, i32), dt: f32) -> bool {
        let d = self.display();
        let stage = stage_on(d.id);
        let full = self.is_filled(stage);
        if self.displays.is_used() {
            self.snapshot.fullscreen = stage != 0;
        }
        if stage != self.over.stage {
            self.over.stage = stage;
            self.over.top.shut();
            if stage != 0 { self.close_menu_here() } else { self.bar_layer.raise() }
        }
        let hide = self.settings.bar.hide;
        // A bar that never leaves gets its ground in the moment in which something fills the display.
        let unseen = self.bar_drawer.gone() || full && !hide.in_full_screen();
        let strip = (self.over.ground.step(full, unseen, dt), self.snapshot.dark);
        if strip != (self.bar.strip, self.bar.dark) {
            (self.bar.strip, self.bar.dark) = strip;
            self.bar_dirty = true;
        }
        if !full && !hide.on_desktop() {
            return false;
        }
        let title = if full && finder::is_own(stage) { TITLE_ROOM } else { 0.0 };
        let seen = Seen {
            touched: Side::Top.touches(&d, pointer),
            over: d.has(pointer) && self.point(pointer.0, pointer.1).1 < bar::HEIGHT + ROOM + title,
            used: self.bar.open.is_some() || self.center.is_some() && self.displays.is_used(),
            pulling: held(VK_LBUTTON) || held(VK_RBUTTON),
        };
        if !full {
            return !self.is_bar_called(seen, dt);
        }
        let s = on(d.id);
        let stays = !hide.in_full_screen() && !s.is_some_and(|s| s.alone);
        !self.over.top.step(seen, dt, || !guest(s.is_some_and(|s| s.calm)).is_left_alone()) && !stays
    }

    /// Whether the pointer has brought a bar that hides over the desktop.
    fn is_bar_called(&mut self, seen: Seen, dt: f32) -> bool {
        let was = self.over.top.is_open();
        let is = self.over.top.step(seen, dt, || true);
        if is && !was {
            // Over a window its letters could not be read without a ground.
            self.bar.grounded = self.settings.bar.ground || is_something_under(&self.display(), (bar::HEIGHT * self.k) as i32);
            self.bar.settle();
            self.bar_dirty = true;
        }
        is
    }

    /// A window of Orchard's own finder in full screen makes way for the bar of its display.
    pub(super) fn tell_the_finder(&mut self) {
        let Some(f) = &self.finder else { return };
        let own = self.over.stage != 0 && finder::is_own(self.over.stage);
        // As many rows as `draw_bar` shows.
        let h = (bar::HEIGHT * self.k).round();
        let seen = if own { (h - (self.bar_drawer.offset() * h).round()) as i32 } else { 0 };
        if seen != self.over.told {
            self.over.told = seen;
            f.make_way(self.origin, seen);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The displays are known once for all threads: tests that make some up take turns.
    pub static TURN: Mutex<()> = Mutex::new(());

    /// A film that fills a display, or none.
    pub fn play(display: isize, window: isize) {
        lock(&STAGES).iter_mut().filter(|s| s.display.id == display).for_each(|s| (s.window, s.calm) = (window, true));
    }

    pub fn call(display: isize) {
        CALLED.store(display, SeqCst);
    }

    const SCREEN: RECT = RECT { left: 0, top: 0, right: 3840, bottom: 2160 };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_maximized_window_does_not_fill_the_display() {
        assert!(covers(&SCREEN, &SCREEN, false));
        assert!(covers(&rect(0, 0, 3840, 2161), &SCREEN, false), "some players are a row too large");
        assert!(covers(&rect(-2560, 0, 3840, 2160), &SCREEN, false), "a window over two displays");
        // The room between the bar and the Dock, and all of the display with its frame outside.
        assert!(!covers(&rect(-11, 28, 3851, 2059), &SCREEN, true));
        assert!(!covers(&rect(-11, -11, 3851, 2171), &SCREEN, true));
        assert!(covers(&SCREEN, &SCREEN, true), "Store apps keep their frame in full screen, but nothing sticks out");
        // What fills another display leaves this one alone.
        assert!(!covers(&rect(3840, 0, 6400, 1440), &SCREEN, false));
        assert!(!covers(&rect(0, -1440, 2560, 0), &SCREEN, false));
    }

    #[test]
    fn games_are_known_by_the_list_of_windows_and_by_their_store() {
        let known = ["d:\\games\\old\\game.exe".to_string()];
        assert!(is_game_path("d:\\games\\old\\game.exe", &known));
        assert!(is_game_path("e:\\steamlibrary\\steamapps\\common\\thing\\thing.exe", &known));
        assert!(is_game_path("c:\\xboxgames\\thing\\content\\thing.exe", &[]));
        for free in ["c:\\program files\\google\\chrome\\application\\chrome.exe", "c:\\program files\\videolan\\vlc\\vlc.exe", "c:\\program files (x86)\\steam\\steam.exe", "d:\\games\\old\\readme.exe"] {
            assert!(!is_game_path(free, &known), "{free}");
        }
    }

    const MAIN: Display = Display { id: 1, origin: (0, 0), size: (3840, 2160), k: 1.5 };
    const LEFT: Display = Display { id: 2, origin: (-2560, 400), size: (2560, 1440), k: 1.25 };

    #[test]
    fn only_the_outermost_pixels_are_the_edge() {
        let all = [MAIN, LEFT];
        for (at, want) in [((100, 0), Some((1, true))), ((100, 1), Some((1, true))), ((100, 2), None), ((3839, 2159), Some((1, false))), ((100, 2157), None), ((100, -5), None), ((3840, 0), None), ((-1, 2159), None)] {
            assert_eq!(edge_at(at, &all, Side::Bottom), want, "{at:?}");
        }
        for (at, want) in [((-1, 400), Some((2, true))), ((-2560, 1839), Some((2, false))), ((-1, 399), None), ((-1, 1840), None)] {
            assert_eq!(edge_at(at, &all, Side::Bottom), want, "{at:?}");
        }
        assert_eq!(edge_at((100, 0), &[LEFT], Side::Bottom), None, "only where somebody wants to know");
    }

    #[test]
    fn a_window_fills_the_display_it_is_on() {
        for d in [MAIN, LEFT] {
            assert!(covers(&area(&d), &area(&d), false));
        }
        assert!(!covers(&area(&LEFT), &area(&MAIN), false) && !covers(&area(&MAIN), &area(&LEFT), false));
        // Maximized with nothing that keeps an edge free, on the left display.
        assert!(!covers(&rect(-2569, 391, 9, 1849), &area(&LEFT), true));
    }

    #[test]
    fn the_mouse_is_heard_only_where_that_is_of_use() {
        let stage = |display, window, calm| Stage { display, window, calm, alone: !calm };
        let (desk, film, game) = (stage(MAIN, 0, false), stage(LEFT, 7, true), stage(LEFT, 8, false));
        let ids = |all: Vec<Display>| all.iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!((ids(heard_on(&[desk, film], false)), ids(heard_on(&[desk, film], true)), ids(heard_on(&[desk, game], false))), (vec![2], vec![1, 2], vec![]));
        assert!(!is_playing(&[desk, film], 7) && is_playing(&[desk, game], 8) && !is_playing(&[desk, game], 9), "next to a game one can work on the other display");
        assert!(!is_playing(&[desk], 0));
    }

    #[test]
    fn what_fills_a_display_is_forgotten_with_it() {
        let _turn = lock(&TURN);
        // Numbers that Windows never gives a display: other tests may ask for real ones meanwhile.
        let (a, b) = (Display { id: -1, ..MAIN }, Display { id: -2, ..LEFT });
        set_displays(&[a, b]);
        lock(&STAGES)[1] = Stage { display: b, window: -70, calm: true, alone: false };
        assert_eq!((stage_on(-1), stage_on(-2), stage_on(-3), is_stage(-70), is_stage(0)), (0, -70, 0, true, false));
        set_displays(&[a, b]);
        assert!(is_stage(-70), "the same displays change nothing");
        set_displays(&[a, Display { origin: (3840, 0), ..b }]);
        assert!(!is_stage(-70), "it has to be looked at anew");
        set_displays(&[]);
        assert_eq!(stage_on(-1), 0);
    }

    #[test]
    fn a_window_of_the_finder_counts_while_it_says_so() {
        let has = |w: isize| lock(&OWN).contains(&w);
        enter_own(77);
        enter_own(79);
        leave_own(78);
        assert!(has(77) && has(79), "one on every display, and another one that closes does not end it");
        leave_own(77);
        assert!(!has(77) && has(79));
        leave_own(79);
        assert!(!has(79));
    }

    /// What can be said here and now, without a word about what is open:
    /// `cargo test --lib -- --ignored --nocapture what_fills_the_display`
    #[test]
    #[ignore = "depends on the computer"]
    fn what_fills_the_display() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let time = |what: &str, f: &mut dyn FnMut()| {
            let mut all: Vec<f64> = (0..40)
                .map(|_| {
                    let t = Instant::now();
                    f();
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            all.sort_by(f64::total_cmp);
            println!("{what:<34} {:.3} ms, worst {:.3}", all[20], all[39]);
        };
        let all = super::super::displays::list(true);
        let find = || {
            let mut windows = None;
            all.iter().map(|d| find_stage(d, unsafe { GetForegroundWindow() }, &mut windows) != 0).collect::<Vec<_>>()
        };
        println!("something fills the displays: {:?}", find());
        println!("games that Windows knows: {}", known_games().len());
        println!("the pointer and its freedom: {:?}", guest(true));
        time("finding that out for all of them", &mut || {
            find();
        });
        time("asking about the guest", &mut || {
            guest(true);
        });
        time("looking for a game", &mut || {
            may_be_game(unsafe { GetForegroundWindow() });
        });
    }

    /// Whether the mouse is heard while another program has it. Move it meanwhile:
    /// `cargo test --lib -- --ignored --nocapture what_the_mouse_says`
    #[test]
    #[ignore = "somebody has to move the mouse"]
    fn what_the_mouse_says() {
        unsafe {
            let ear = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            let ears = Ears::new(ear);
            assert!(ears.is_some());
            let (start, mut heard, mut woken) = (Instant::now(), 0, 0);
            let (from, mut far) = (super::super::cursor(), 0);
            let mut m = MSG::default();
            while start.elapsed() < Duration::from_secs(8) {
                let rest = QUEUE_STATUS_FLAGS(QS_ALLINPUT.0 & !QS_RAWINPUT.0);
                MsgWaitForMultipleObjectsEx(None, NAP.as_millis() as u32, rest, MWMO_INPUTAVAILABLE);
                MsgWaitForMultipleObjectsEx(None, 500, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                woken += 1;
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    heard += (m.message == WM_INPUT) as u32;
                    DispatchMessageW(&m);
                }
                let at = super::super::cursor();
                far = far.max((at.0 - from.0).abs().max((at.1 - from.1).abs()));
            }
            println!("in 8 seconds: {heard} reports of the mouse, woken {woken} times, the pointer went {far} pixels");
            drop(ears);
        }
    }
}
