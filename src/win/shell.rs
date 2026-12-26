//! Orchard's place next to the Windows shell: the taskbar and the docking of windows at the edges of the screen step
//! aside while it runs and always come back.

use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use windows::Win32::Foundation::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use super::displays;
use crate::ui::displays::{Display, Side};

fn taskbars() -> Vec<HWND> {
    let mut all = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        while let Ok(h) = unsafe { FindWindowExW(None, last, class, PCWSTR::null()) } {
            if h.is_invalid() || all.len() > 32 {
                break;
            }
            all.push(h);
            last = Some(h);
        }
    }
    all
}

fn bar_data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
}

/// Whether the taskbar hides by itself (1) and the like, as the user has set it.
pub fn taskbar_state() -> u32 {
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut bar_data(HWND::default())) as u32 }
}

fn set_taskbar_state(state: u32) {
    if let Some(&tray) = taskbars().first() {
        let mut d = bar_data(tray);
        d.lParam = LPARAM(state as isize);
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
    }
}

/// Hides the taskbar. While it hides by itself Windows keeps no room free for it.
pub fn hide_taskbar() {
    if taskbar_state() & ABS_AUTOHIDE == 0 {
        set_taskbar_state(ABS_AUTOHIDE);
    }
    keep_taskbar_hidden();
}

/// Explorer shows it again at times, for example after a change of the displays.
pub fn keep_taskbar_hidden() {
    for h in taskbars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
}

/// Puts the taskbar away in the moment in which Explorer shows it, as it does when a window closes. Until then it
/// would come up over the Dock as soon as the pointer touches the bottom of the screen.
pub struct Watch(HWINEVENTHOOK);

impl Watch {
    /// Watches the Explorer that runs now: a new one needs a new watch.
    pub fn new() -> Option<Watch> {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(*taskbars().first()?, Some(&mut pid)) };
        let hook = unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(shown), pid, 0, WINEVENT_OUTOFCONTEXT) };
        (pid != 0 && !hook.is_invalid()).then_some(Watch(hook))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && matches!(super::apps::class_of(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
    }
}

fn state_file() -> std::path::PathBuf {
    super::config::folder().join("taskbar.txt")
}

/// What was before Orchard changed it. `None` is what it leaves alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Before {
    pub taskbar: Option<u32>,
    /// Whether Windows docks windows that are dragged to an edge.
    pub docking: Option<bool>,
}

/// Room for the state of the taskbar; the rest is above it, so that a file of an earlier Orchard still says the same.
const BAR: u32 = 0xff;
const NO_BAR: u32 = 0x100;
const DOCKS: u32 = 0x200;
const DOCKS_NOT: u32 = 0x400;

impl Before {
    pub fn number(self) -> u32 {
        self.taskbar.map_or(NO_BAR, |t| t & BAR) | self.docking.map_or(0, |d| if d { DOCKS } else { DOCKS_NOT })
    }

    pub fn from_number(n: u32) -> Before {
        let docking = if n & DOCKS != 0 { Some(true) } else { (n & DOCKS_NOT != 0).then_some(false) };
        Before { taskbar: (n & NO_BAR == 0).then_some(n & BAR), docking }
    }

    pub fn is_nothing(self) -> bool {
        self == Before::default()
    }

    /// Only what the other one says nothing about.
    pub fn without(self, other: Before) -> Before {
        Before { taskbar: self.taskbar.filter(|_| other.taskbar.is_none()), docking: self.docking.filter(|_| other.docking.is_none()) }
    }
}

fn save_state(file: &std::path::Path, before: Before) -> std::io::Result<()> {
    super::config::replace(file, before.number().to_string().as_bytes())
}

fn read_state(file: &std::path::Path) -> std::io::Result<Option<Before>> {
    use std::io::ErrorKind;
    let text = match super::config::retry(|| std::fs::read_to_string(file)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    parse_state(&text).map(Some).ok_or_else(|| ErrorKind::InvalidData.into())
}

fn parse_state(text: &str) -> Option<Before> {
    let n: u32 = text.trim_start_matches('\u{feff}').trim().parse().ok()?;
    let before = Before::from_number(n);
    (before.number() == n).then_some(before)
}

/// A shutdown may leave no time to wait for a locked file.
pub fn saved_state() -> Option<Before> {
    parse_state(&std::fs::read_to_string(state_file()).ok()?)
}

pub fn previous() -> std::io::Result<Option<Before>> {
    read_state(&state_file())
}

/// Explicit recovery can bring back the taskbar even if its file was lost.
/// A lock is temporary and must not be mistaken for a missing record.
fn manual_record(file: &std::path::Path) -> Option<Before> {
    match read_state(file) {
        Ok(Some(saved)) => Some(saved),
        Err(e) if e.kind() != std::io::ErrorKind::InvalidData => None,
        _ => Some(Before { taskbar: Some(0), docking: None }),
    }
}

pub fn manual_restore() -> bool {
    let Some(_turn) = Turn::take() else { return false };
    !is_owned(ONLY) && manual_record(&state_file()).is_some_and(restore)
}

/// Make sure both the recovery record and the helper are ready *before* changing
/// the desktop. On any failure leave Windows in charge of the taskbar and tiling.
pub fn prepare(saved: Option<Before>, before: Before, split: bool) -> bool {
    prepare_with(&state_file(), saved, before, split, |s| give_back(s, show_taskbar), |s| start_guard(s).is_ok())
}

fn prepare_with(file: &std::path::Path, saved: Option<Before>, before: Before, split: bool,
                mut give: impl FnMut(Before) -> bool, guard: impl FnOnce(Before) -> bool) -> bool {
    let previous = saved.unwrap_or_default();
    let left = previous.without(before);
    // Keep the entire old recovery record until the handover is complete. In
    // particular, Explorer may still be starting up when the new process starts.
    let recorded = (!before.is_nothing() || split)
        && (left.is_nothing() || give(left))
        && save_state(file, before).is_ok();
    if recorded && guard(before) {
        return true;
    }
    if (recorded || saved.is_some()) && (previous.is_nothing() || give(previous)) {
        let _ = std::fs::remove_file(file);
    }
    false
}

fn show_taskbar(state: u32) -> bool {
    set_taskbar_state(state);
    let all = taskbars();
    for h in &all {
        let _ = unsafe { ShowWindow(*h, SW_SHOWNA) };
    }
    !all.is_empty()
}

/// Brings everything back the way it was before. `false` when there is no taskbar at the moment, because the Explorer has
/// ended or is just starting: then it stays written down how it has to be.
pub fn restore(before: Before) -> bool {
    restore_with(before, show_taskbar)
}

fn give_back(before: Before, taskbar: impl FnOnce(u32) -> bool) -> bool {
    if let Some(on) = before.docking {
        set_docking(on);
    }
    before.taskbar.is_none_or(taskbar)
}

fn restore_with(before: Before, taskbar: impl FnOnce(u32) -> bool) -> bool {
    super::split::restore_left();
    let back = give_back(before, taskbar);
    if back {
        let _ = std::fs::remove_file(state_file());
    }
    back
}

/// Orchard owns this for as long as it runs.
pub const ONLY: PCWSTR = w!("Local\\Orchard");
const STATE: PCWSTR = w!("Local\\Orchard State");

/// Whether another process has this and is alive. One that only asks whether to end Orchard has it open, but does not own it.
fn is_owned(mutex: PCWSTR) -> bool {
    unsafe {
        let Ok(m) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, mutex) else { return false };
        let owned = WaitForSingleObject(m, 0) == WAIT_TIMEOUT;
        if !owned {
            let _ = ReleaseMutex(m);
        }
        let _ = CloseHandle(m);
        owned
    }
}

/// Whether the Orchard before this one is just ending: without its Dock it cannot be asked to any more. From then on `only`
/// is ours.
pub fn comes_free(only: HANDLE) -> bool {
    let ends = unsafe { FindWindowW(super::window::CLASS, w!("Orchard Dock")) }.is_err();
    unsafe { matches!(WaitForSingleObject(only, if ends { 5000 } else { 0 }), WAIT_OBJECT_0 | WAIT_ABANDONED) }
}

/// Only one at a time reads what has to be given back or changes it: an Orchard that starts, or the guard of the one before.
pub struct Turn(HANDLE);

impl Turn {
    pub fn take() -> Option<Turn> {
        Self::acquire(STATE, 20_000)
    }

    /// The standalone Finder and the desktop have separate profile writers.
    /// Their read/merge/replace operations run only on the writer threads.
    pub fn profile() -> Option<Turn> {
        Self::acquire(w!("Local\\Orchard Finder Profile"), 3_000)
    }

    pub(super) fn acquire(name: PCWSTR, timeout: u32) -> Option<Turn> {
        unsafe {
            let m = CreateMutexW(None, false, name).ok()?;
            if matches!(WaitForSingleObject(m, timeout), WAIT_OBJECT_0 | WAIT_ABANDONED) {
                Some(Turn(m))
            } else {
                let _ = CloseHandle(m);
                None
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Whether Windows docks windows that are dragged to an edge of the screen.
pub fn docking() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETDOCKMOVING, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}

/// Only until the user signs out: nothing is written to the profile. The keys of Windows for the same go on working.
pub fn set_docking(on: bool) {
    let _ = unsafe { SystemParametersInfoW(SPI_SETDOCKMOVING, on as u32, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
}

/// Keeps a strip along an edge of a display free of maximized windows.
///
/// All of that is asked of the Explorer, which answers when it has time and moves other windows about for it. The Dock
/// goes from one display to another while the user looks on, so a thread does the asking, one thing after the other.
pub struct Edge(isize);

enum Errand {
    New(isize),
    Remove(isize),
    Reserve(isize, Side, Display, i32, Sender<RECT>),
    /// Says when everything before it is done.
    Tell(Sender<()>),
}

static ERRANDS: LazyLock<Sender<Errand>> = LazyLock::new(|| {
    let (send, wanted) = channel();
    std::thread::spawn(move || {
        while let Ok(e) = wanted.recv() {
            run_errand(e);
        }
    });
    send
});

fn run_errand(e: Errand) {
    let data = |id: isize| bar_data(HWND(id as *mut _));
    let tell_explorer = |what: u32, d: &mut APPBARDATA| {
        // A test must not push the windows of the user about.
        if !cfg!(test) {
            unsafe { SHAppBarMessage(what, d) };
        }
    };
    match e {
        Errand::New(id) => {
            let mut d = data(id);
            d.uCallbackMessage = super::window::WM_EDGE;
            tell_explorer(ABM_NEW, &mut d);
        }
        Errand::Remove(id) => {
            #[cfg(test)]
            tests::HELD.lock().unwrap().retain(|h| h.0 != id);
            tell_explorer(ABM_REMOVE, &mut data(id));
        }
        Errand::Reserve(id, side, display, depth, tell) => {
            let mut d = data(id);
            let (left, top, right, bottom) = side.strip(&display, depth);
            (d.uEdge, d.rc) = (edge_of(side), RECT { left, top, right, bottom });
            tell_explorer(ABM_QUERYPOS, &mut d);
            #[cfg(test)]
            tests::make_way(id, side, &mut d.rc);
            d.rc = as_deep(d.rc, side, depth);
            tell_explorer(ABM_SETPOS, &mut d);
            #[cfg(test)]
            tests::keep(id, side, d.rc);
            let _ = tell.send(d.rc);
        }
        Errand::Tell(tell) => {
            let _ = tell.send(());
        }
    }
}

fn edge_of(side: Side) -> u32 {
    match side {
        Side::Top => ABE_TOP,
        Side::Bottom => ABE_BOTTOM,
        Side::Left => ABE_LEFT,
        Side::Right => ABE_RIGHT,
    }
}

/// A strip that Windows has moved away from the edge because something else is there, with all of its depth.
fn as_deep(r: RECT, side: Side, depth: i32) -> RECT {
    match side {
        Side::Top => RECT { bottom: r.top + depth, ..r },
        Side::Bottom => RECT { top: r.bottom - depth, ..r },
        Side::Left => RECT { right: r.left + depth, ..r },
        Side::Right => RECT { left: r.right - depth, ..r },
    }
}

/// The strip that an edge gets, once that is known.
pub struct Given(Receiver<RECT>);

impl Given {
    /// Another bar may already be at the edge itself. `None` when the Explorer does not answer.
    pub fn wait(self) -> Option<RECT> {
        self.0.recv_timeout(Duration::from_secs(1)).ok()
    }
}

impl Edge {
    pub fn new(hwnd: HWND) -> Edge {
        let id = hwnd.0 as isize;
        let _ = ERRANDS.send(Errand::New(id));
        Edge(id)
    }

    pub fn reserve(&self, side: Side, display: &Display, depth: i32) -> Given {
        let (tell, given) = channel();
        let _ = ERRANDS.send(Errand::Reserve(self.0, side, *display, depth, tell));
        Given(given)
    }
}

/// Registers an edge once more: with an Explorer that does not know it, or before it goes to another display.
pub fn renew(e: &Edge) {
    let _ = ERRANDS.send(Errand::Remove(e.0));
    let _ = ERRANDS.send(Errand::New(e.0));
}

impl Drop for Edge {
    fn drop(&mut self) {
        let _ = ERRANDS.send(Errand::Remove(self.0));
    }
}

/// After a crash the Explorer keeps the strips of windows that are gone until something changes at the edges of their
/// display. Where a taskbar has just come back that is so already; a display without one is given a reason.
fn free_lost_strips() {
    let with_taskbar: Vec<isize> = taskbars().iter().map(|h| displays::display_of(h.0 as isize)).collect();
    for d in displays::list(true).iter().filter(|d| !with_taskbar.contains(&d.id) && displays::has_strips(d)) {
        let Ok(own) = (unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!("Orchard"), WS_POPUP, 0, 0, 0, 0, None, None, None, None) }) else { return };
        let id = own.0 as isize;
        run_errand(Errand::New(id));
        run_errand(Errand::Reserve(id, Side::Top, *d, 1, channel().0));
        run_errand(Errand::Remove(id));
        let _ = unsafe { DestroyWindow(own) };
    }
}

/// Waits until the Explorer has done all that it was asked for: before Orchard ends the strips have to be free again.
pub fn finish_errands() {
    let (tell, done) = channel();
    let _ = ERRANDS.send(Errand::Tell(tell));
    let _ = done.recv_timeout(Duration::from_secs(3));
}

/// Starts a second, tiny Orchard that waits for this one to end, whatever the reason, and brings everything
/// back.
///
/// It is a copy with a name of its own: `taskkill /im orchard.exe` ends everything of that name, and the guard has to
/// outlive it.
pub fn start_guard(before: Before) -> std::io::Result<()> {
    let me = std::env::current_exe()?;
    let copy = super::config::folder().join("orchard-guard.exe");
    let _ = std::fs::create_dir_all(super::config::folder());
    // This fails while an earlier guard is still finishing: its copy does just as well.
    let _ = std::fs::copy(&me, &copy);
    let words = ["--guard".to_string(), std::process::id().to_string(), before.number().to_string(), me.display().to_string()];
    // A terminal that is closed ends all that was started from it, and so does `taskkill /t`: as a child of the Explorer
    // the guard outlives that too.
    let start = |program: &std::path::Path| start_from_explorer(program, &words).or_else(|_| std::process::Command::new(program).args(&words).spawn().map(drop));
    // Some computers do not let programs run from there: a guard with the common name is better than none.
    start(&copy).or_else(|_| start(&me))
}

/// Starts a program as if the Explorer had done it.
fn start_from_explorer(program: &std::path::Path, words: &[String]) -> windows::core::Result<()> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
        let explorer = OpenProcess(PROCESS_CREATE_PROCESS, false, pid)?;
        let mut size = 0;
        // The first call only tells how much room the list needs.
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
        let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
        let done = InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).and_then(|_| {
            let parent = Some((&raw const explorer).cast());
            let made = UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize, parent, size_of::<HANDLE>(), None, None).and_then(|_| {
                let start = STARTUPINFOEXW { StartupInfo: STARTUPINFOW { cb: size_of::<STARTUPINFOEXW>() as u32, ..Default::default() }, lpAttributeList: list };
                let mut line: Vec<u16> = format!("\"{}\" {}", program.display(), words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" ")).encode_utf16().chain([0]).collect();
                let mut new = PROCESS_INFORMATION::default();
                CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, false, EXTENDED_STARTUPINFO_PRESENT, None, None, &start.StartupInfo, &mut new)?;
                let _ = CloseHandle(new.hThread);
                CloseHandle(new.hProcess)
            });
            DeleteProcThreadAttributeList(list);
            made
        });
        let _ = CloseHandle(explorer);
        done
    }
}

#[derive(Debug, PartialEq, Eq)]
enum GuardStep { Retry, Finished, HandedOver }

/// Hold the same lock as startup and manual recovery through the whole
/// operation. A timeout does not confer ownership. A normal exit that has
/// already removed the record must not reapply the user's old settings.
fn guard_step(turn: Option<Turn>, clean: bool, file: &std::path::Path,
              running: impl FnOnce() -> bool, recover: impl FnOnce(bool) -> bool) -> GuardStep {
    let Some(_turn) = turn else { return GuardStep::Retry };
    if running() {
        return GuardStep::HandedOver;
    }
    let saved = read_state(file);
    if clean && matches!(saved, Ok(None)) {
        return GuardStep::Finished;
    }
    // A missing or unreadable file after a crash still leaves the helper's
    // own copy of the taskbar and docking state.
    if recover(matches!(saved, Ok(Some(_)))) { GuardStep::Finished } else { GuardStep::Retry }
}

/// `program` is the Orchard that is watched. If it breaks down it is started again, as a Mac does with its Dock.
pub fn guard(pid: u32, before: Before, program: Option<&std::path::Path>) {
    let (mut clean, mut broken) = (false, false);
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let ended = WaitForSingleObject(p, INFINITE) == WAIT_OBJECT_0;
            let mut code = 0;
            let [mut born, mut died, mut kernel, mut user] = [FILETIME::default(); 4];
            let exited = ended && GetExitCodeProcess(p, &mut code).is_ok();
            clean = exited && code == 0;
            let known = exited && GetProcessTimes(p, &mut born, &mut died, &mut kernel, &mut user).is_ok();
            let at = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
            broken = known && broke_down(code, at(died).saturating_sub(at(born)) / 10_000_000);
            let _ = CloseHandle(p);
        }
    }
    // An Explorer that has gone too is back within seconds. A new Orchard
    // may already own the desktop (and have a guard of its own).
    let file = state_file();
    for _ in 0..60 {
        let step = guard_step(Turn::acquire(STATE, 250), clean, &file, || is_owned(ONLY), |recorded| {
            if !restore(before) { return false; }
            if recorded { free_lost_strips(); }
            true
        });
        match step {
            GuardStep::HandedOver => return,
            GuardStep::Finished => break,
            GuardStep::Retry => std::thread::sleep(Duration::from_secs(1)),
        }
    }
    if let Some(program) = program.filter(|_| broken && wait_for_memory()) {
        // Someone may have started it by hand meanwhile: another one would only ask whether to end that.
        if !is_owned(ONLY) && unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
            let _ = start_from_explorer(program, &[]);
        }
    }
}

/// Whether a program with this exit code broke down by itself and had worked before: one that fails right after its start
/// would do so again and again. `taskkill` and the Task Manager leave a 1, a closed terminal its own code. 101 is what Rust
/// itself leaves after a mistake in the program.
fn broke_down(code: u32, seconds: u64) -> bool {
    (code == 101 || code >= 0xc000_0000 && code != STATUS_CONTROL_C_EXIT.0 as u32) && seconds >= 60
}

/// It may have ended because there was no memory left. Gives up after ten minutes.
fn wait_for_memory() -> bool {
    for _ in 0..300 {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() || m.ullAvailPageFile > 1 << 30 {
            return true;
        }
    }
    false
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The strips that windows have asked for, which nobody has given them.
    pub static STRIPS: std::sync::Mutex<Vec<(isize, crate::win::behind::Area)>> = std::sync::Mutex::new(Vec::new());
    /// Those that are there now, as the Explorer would know them.
    pub static HELD: std::sync::Mutex<Vec<(isize, Side, RECT)>> = std::sync::Mutex::new(Vec::new());

    /// What the Explorer does with a strip where another one is already: it moves the nearer edge behind that.
    pub fn make_way(id: isize, side: Side, r: &mut RECT) {
        for (_, _, o) in HELD.lock().unwrap().iter().filter(|h| h.0 != id && h.1 == side) {
            if o.left < r.right && o.right > r.left && o.top < r.bottom && o.bottom > r.top {
                match side {
                    Side::Top => r.top = o.bottom,
                    Side::Bottom => r.bottom = o.top,
                    Side::Left => r.left = o.right,
                    Side::Right => r.right = o.left,
                }
            }
        }
    }

    pub fn keep(id: isize, side: Side, r: RECT) {
        let mut held = HELD.lock().unwrap();
        held.retain(|h| h.0 != id);
        held.push((id, side, r));
        STRIPS.lock().unwrap().push((id, (r.left, r.top, r.right, r.bottom)));
    }

    #[test]
    fn only_an_orchard_that_broke_down_comes_back() {
        assert!(broke_down(0xc000_0409, 3300), "no memory left, 25.12.2026");
        assert!(broke_down(0xc000_0005, 60));
        assert!(broke_down(101, 60), "the code with which Rust ends a program after a mistake in it");
        assert!(!broke_down(0xc000_0005, 5), "it would never end");
        assert!([0, 1, 0xc000_013a, 0x4001_0004].iter().all(|&code| !broke_down(code, 3600)));
    }

    #[test]
    fn what_was_before_survives_the_way_through_a_file() {
        for taskbar in [None, Some(0), Some(3)] {
            for docking in [None, Some(false), Some(true)] {
                let b = Before { taskbar, docking };
                assert_eq!(Before::from_number(b.number()), b);
            }
        }
        // An earlier Orchard only knew the taskbar.
        assert_eq!(Before::from_number(2), Before { taskbar: Some(2), docking: None });
    }

    #[test]
    fn what_this_orchard_leaves_alone_is_brought_back_at_once() {
        let (all, none) = (Before { taskbar: Some(0), docking: Some(true) }, Before::default());
        assert_eq!((all.without(all), all.without(none), none.without(all)), (none, all, none));
        // After a power cut the user has turned the hiding off.
        assert_eq!(all.without(Before { taskbar: None, docking: Some(true) }), Before { taskbar: Some(0), docking: None });
    }

    #[test]
    fn a_recovery_record_is_ready_before_taking_over_and_failures_leave_windows_in_charge() {
        let root = std::env::temp_dir().join(format!("orchard-test-{}-takeover", std::process::id()));
        let file = root.join("taskbar.txt");
        let before = Before { taskbar: Some(3), docking: Some(false) };
        let keep = Before { taskbar: None, docking: Some(false) };
        assert_eq!(read_state(&file).unwrap(), None);
        // The helper sees the record even if it is unable to start.
        assert!(!prepare_with(&file, None, before, true, |_| panic!(), |snapshot| {
            assert_eq!(read_state(&file).unwrap(), Some(snapshot));
            false
        }));
        assert!(!file.exists());
        // Pretend Explorer is missing and a taskbar left by an earlier Orchard
        // cannot yet be restored. Do not lose that record to the new settings.
        save_state(&file, before).unwrap();
        assert!(!prepare_with(&file, Some(before), keep, true, |_| false, |_| panic!()));
        assert_eq!(read_state(&file).unwrap(), Some(before));
        let mut given = Vec::new();
        assert!(prepare_with(&file, Some(before), keep, true, |s| { given.push(s); true }, |s| s == keep));
        assert_eq!(given, [Before { taskbar: Some(3), docking: None }]);
        assert_eq!(read_state(&file).unwrap(), Some(keep));
        assert!(!prepare_with(&file, Some(keep), Before::default(), false, |s| s == keep, |_| panic!()));
        assert!(!file.exists());
        std::fs::create_dir(&file).unwrap();
        assert!(!prepare_with(&file, None, before, true, |_| panic!(), |_| panic!("no record, no takeover")));
        assert!(file.is_dir());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unreadable_or_truncated_recovery_record_is_distinct_from_a_new_profile() {
        let root = std::env::temp_dir().join(format!("orchard-test-{}-saved-state", std::process::id()));
        let file = root.join("taskbar.txt");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&file, "\u{feff}2\r\n").unwrap();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&file).unwrap();
        assert_eq!(manual_record(&file), None, "a locked profile must not be reset");
        drop(held);
        assert_eq!(read_state(&file).unwrap(), Some(Before::from_number(2)));
        std::fs::write(&file, "").unwrap();
        assert_eq!(read_state(&file).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(manual_record(&file), Some(Before::from_number(0)));
        assert_eq!(parse_state("4294967295"), None);
        assert_eq!(parse_state(&(DOCKS | DOCKS_NOT).to_string()), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_guard_cannot_act_while_another_owner_is_restoring_or_starting_up() {
        const NAME: PCWSTR = w!("Local\\Orchard Test Recovery Turn");
        let turn = Turn::acquire(NAME, 0).unwrap();
        let other = std::thread::spawn(|| {
            guard_step(Turn::acquire(NAME, 0), false, std::path::Path::new(""), || panic!(), |_| panic!())
        });
        assert_eq!(other.join().unwrap(), GuardStep::Retry);
        drop(turn);
        let step = guard_step(Turn::acquire(NAME, 0), false, std::path::Path::new(""), || true, |_| panic!());
        assert_eq!(step, GuardStep::HandedOver);
    }

    #[test]
    fn a_guard_skips_a_completed_exit_but_still_recovers_a_crash_or_a_failed_restore() {
        let root = std::env::temp_dir().join(format!("orchard-test-{}-guard", std::process::id()));
        let file = root.join("taskbar.txt");
        std::fs::create_dir(&root).unwrap();
        let take = || Turn::acquire(PCWSTR::null(), 0);
        assert_eq!(guard_step(take(), true, &file, || false, |_| panic!("already restored")), GuardStep::Finished);
        let mut calls = Vec::new();
        let mut recover = |recorded| { calls.push(recorded); true };
        assert_eq!(guard_step(take(), false, &file, || false, &mut recover), GuardStep::Finished);
        save_state(&file, Before::from_number(2)).unwrap();
        assert_eq!(guard_step(take(), true, &file, || false, |_| false), GuardStep::Retry);
        assert_eq!(guard_step(take(), true, &file, || false, &mut recover), GuardStep::Finished);
        std::fs::write(&file, "").unwrap();
        assert_eq!(guard_step(take(), true, &file, || false, recover), GuardStep::Finished);
        assert_eq!(calls, [false, true, false]);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn without_a_taskbar_it_stays_written_down_how_it_was() {
        let _turn = crate::win::displays::tests::turn();
        std::fs::create_dir_all(crate::win::config::folder()).unwrap();
        let before = Before { taskbar: Some(3), docking: None };
        save_state(&state_file(), before).unwrap();
        assert!(!restore_with(before, |_| false) && saved_state() == Some(before), "the Explorer has ended too");
        let mut told = None;
        assert!(restore_with(before, |state| told.replace(state).is_none()) && saved_state().is_none());
        assert_eq!(told, Some(3));
        save_state(&state_file(), Before::default()).unwrap();
        assert!(restore_with(Before::default(), |_| panic!("the taskbar was left alone")) && saved_state().is_none());
    }

    #[test]
    fn only_the_owner_may_update_a_shared_profile() {
        const NAME: PCWSTR = w!("Local\\Orchard Test Profile Turn");
        let turn = Turn::acquire(NAME, 0).unwrap();
        assert!(!std::thread::spawn(|| Turn::acquire(NAME, 0).is_some()).join().unwrap());
        drop(turn);
        assert!(std::thread::spawn(|| Turn::acquire(NAME, 0).is_some()).join().unwrap());
    }

    #[test]
    fn only_an_orchard_that_lives_counts() {
        const NAME: PCWSTR = w!("Local\\Orchard Test Only");
        assert!(!is_owned(NAME), "there is none");
        let (told, tell) = channel();
        let (end, wait) = channel::<()>();
        let first = std::thread::spawn(move || {
            let m = unsafe { CreateMutexW(None, true, NAME) }.unwrap();
            told.send(m.0 as isize).unwrap();
            let _ = wait.recv();
        });
        let first_has = tell.recv().unwrap();
        // One that asks whether to end the first one opens it as well.
        let asks = unsafe { CreateMutexW(None, true, NAME) }.unwrap();
        assert!(is_owned(NAME));
        drop(end);
        first.join().unwrap();
        assert!(!is_owned(NAME), "the first one has died, and only the question is left");
        assert!(!is_owned(NAME), "looking changes nothing");
        assert!(comes_free(asks), "and then the second one can be the only one");
        assert!(std::thread::spawn(|| is_owned(NAME)).join().unwrap());
        for m in [asks, HANDLE(first_has as *mut _)] {
            let _ = unsafe { CloseHandle(m) };
        }
    }

    #[test]
    fn a_strip_keeps_its_depth_where_windows_puts_it() {
        // On top of a taskbar that stays, on a display to the left of the main one.
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(as_deep(r(-1920, 240, 0, 260), Side::Top, 26), r(-1920, 240, 0, 266));
        assert_eq!(as_deep(r(-1920, 1140, 0, 1200), Side::Bottom, 90), r(-1920, 1110, 0, 1200));
        assert_eq!(as_deep(r(-1880, 0, -1800, 900), Side::Left, 90), r(-1880, 0, -1790, 900));
        assert_eq!(as_deep(r(-90, 0, -40, 900), Side::Right, 90), r(-130, 0, -40, 900));
    }

    /// Asks where a strip would be and never for the strip itself: nothing on the desktop changes.
    #[test]
    fn another_thread_may_ask_for_a_window() {
        use crate::win::window::{Layer, register};
        register();
        let l = Layer::new(w!("Orchard Test")).unwrap();
        let id = l.id();
        let asked = std::thread::spawn(move || unsafe {
            let mut d = bar_data(HWND(id as *mut _));
            d.uCallbackMessage = WM_NULL;
            let new = SHAppBarMessage(ABM_NEW, &mut d);
            (d.uEdge, d.rc) = (ABE_TOP, RECT { left: 0, top: 0, right: 800, bottom: 26 });
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            SHAppBarMessage(ABM_REMOVE, &mut d);
            // Where another bar is already it is moved, and only its upper edge.
            (new, as_deep(d.rc, Side::Top, 26))
        });
        let (new, r) = asked.join().unwrap();
        // Without a desktop, as on a build server, there is nobody to answer.
        if !unsafe { GetShellWindow() }.is_invalid() {
            assert!(new == 1 && r.top >= 0 && r.bottom == r.top + 26, "{new} {r:?}");
        }
    }
}
