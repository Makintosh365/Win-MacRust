//! Alt and Tab switch between programs, as on a Mac.
//!
//! Windows keeps these keys for itself, so they have to be heard before it does. A thread that does nothing else hears
//! every key and passes all but those of the switcher on at once; none is kept, counted or written down. What a key does
//! is decided in `ui/switcher.rs`. If this thread is too slow, or Windows takes the keys away from it, or the rest of
//! Orchard hangs, the switcher of Windows is simply there again.

use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::keys::{Combo, HotKey};
use super::window::{self, Input, Layer};
use super::{Desk, actions, apps, full, genie, held};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::Backdrop;
use crate::ui::switcher::{App, BLUR, Held, Keys, Order, Say, Stroke, Switcher, decide};

/// The numbers of the keys that go through the windows of one program.
const WINDOWS: [(i32, &str); 2] = [(31, "alt+`"), (32, "alt+shift+`")];
/// A key that no keyboard has. After it Alt is no longer a key that was pressed alone, which would open a menu of the
/// program in front as soon as it is let go.
const NOBODY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
/// If the rest of Orchard has not heard of a key for this long, in milliseconds, it hangs.
const DEAF: u32 = 400;
/// So much can be said before anything is heard.
const ROOM: usize = 256;
/// A key that is held repeats sooner than this. One that comes later was let go where nobody could hear it.
const REPEAT: u32 = 1200;

/// The round that is on: from the first Tab until Alt is let go. Zero without any.
static ROUND: AtomicU32 = AtomicU32::new(0);
/// How often something was said and heard, and when the first of what was not heard yet.
static SAID: AtomicU32 = AtomicU32::new(0);
static HEARD: AtomicU32 = AtomicU32::new(0);
static SAID_AT: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static KEYS: Cell<Keys> = const { Cell::new(Keys::NONE) };
    /// When one of the keys was last ours.
    static OURS: Cell<u32> = const { Cell::new(0) };
    static WAY: OnceCell<(SyncSender<(u32, Say)>, isize)> = const { OnceCell::new() };
}

fn stroke_of(key: VIRTUAL_KEY, scan: u32) -> Option<Stroke> {
    Some(match key {
        VK_TAB => Stroke::Tab,
        VK_MENU | VK_LMENU | VK_RMENU => Stroke::Alt,
        VK_LEFT => Stroke::Left,
        VK_RIGHT => Stroke::Right,
        VK_ESCAPE => Stroke::Escape,
        VK_Q => Stroke::Quit,
        VK_H => Stroke::Hide,
        VK_OEM_3 => Stroke::Grave,
        // Where it is on the keyboard, whatever letter the language has there.
        _ if scan == 0x29 => Stroke::Grave,
        _ => return None,
    })
}

/// Whether the switcher may come now. A program of an administrator would not let Orchard bring anything in front of it.
fn is_free() -> bool {
    let front = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    let deaf = SAID.load(SeqCst) != HEARD.load(SeqCst) && unsafe { GetTickCount() }.wrapping_sub(SAID_AT.load(SeqCst)) > DEAF;
    !deaf && !full::is_left_alone() && (pid == 0 || apps::listens(pid))
}

fn say(round: u32, what: Say) {
    WAY.with(|w| {
        let Some((way, dock)) = w.get() else { return };
        if SAID.load(SeqCst) == HEARD.load(SeqCst) {
            SAID_AT.store(unsafe { GetTickCount() }, SeqCst);
        }
        SAID.fetch_add(1, SeqCst);
        // Its room is there from the beginning: a request for memory may have to wait (see `patience.rs`), and every key of
        // the user with it. When it is full nobody has listened for long.
        if way.try_send((round, what)).is_err() {
            SAID.fetch_sub(1, SeqCst);
        }
        let _ = unsafe { PostMessageW(Some(HWND(*dock as *mut _)), window::WM_NEWS, WPARAM(0), LPARAM(0)) };
    });
}

/// One of the keys of the switcher has moved. Returns whether nobody else gets it.
fn take(s: Stroke, k: &KBDLLHOOKSTRUCT) -> bool {
    let mut keys = KEYS.get();
    let round = ROUND.load(SeqCst);
    // The switcher may have ended the round by itself.
    keys.on &= round != 0;
    if !keys.on && k.time.wrapping_sub(OURS.get()) > REPEAT {
        keys = Keys::NONE;
    }
    if keys.is_idle() && s != Stroke::Tab {
        KEYS.set(keys);
        return false;
    }
    let was = keys.on;
    let with = Held { alt: k.flags.0 & LLKHF_ALTDOWN.0 != 0, shift: held(VK_SHIFT), ctrl: held(VK_CONTROL) };
    let down = k.flags.0 & LLKHF_UP.0 == 0;
    let (what, ours) = decide(&mut keys, s, down, with, is_free);
    KEYS.set(keys);
    if ours {
        OURS.set(k.time);
    }
    let round = if keys.on && !was {
        // No two begin at the same time.
        let next = k.time.max(1);
        ROUND.store(next, SeqCst);
        next
    } else {
        round
    };
    // Alt and Shift by themselves are the keys for another language: they must not seem to be alone either.
    if keys.on && (!was || down && with.shift) {
        press_nobody();
    }
    if was && !keys.on {
        ROUND.store(0, SeqCst);
    }
    if let Some(what) = what {
        say(round, what);
    }
    ours
}

unsafe extern "system" fn key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // Windows keeps it for as long as this call takes.
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if stroke_of(VIRTUAL_KEY(k.vkCode as u16), k.scanCode).is_some_and(|s| take(s, k)) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

pub(super) fn press_nobody() {
    let one = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: NOBODY, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    unsafe { SendInput(&[one(KEYBD_EVENT_FLAGS(0)), one(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

/// Windows lets only that program bring a window to the front that has caused the last input. This is one of the mouse in
/// which nothing happens.
fn allow_to_front() {
    let nothing = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT::default() } };
    unsafe { SendInput(&[nothing], size_of::<INPUT>() as i32) };
}

/// Listens to the keys for as long as it is there.
struct Ears {
    said: Receiver<(u32, Say)>,
    thread: u32,
}

impl Ears {
    /// `dock` is the window that is woken when something was said.
    fn new(dock: isize) -> Option<Ears> {
        let (way, said) = sync_channel(ROOM);
        let (ready, started) = channel();
        let run = move || unsafe {
            WAY.with(|w| drop(w.set((way, dock))));
            // Every key of every program waits for this thread.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            let hook = GetModuleHandleW(None).and_then(|own| SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), Some(own.into()), 0));
            let _ = ready.send(hook.is_ok().then(|| GetCurrentThreadId()));
            let Ok(hook) = hook else { return };
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
            let _ = UnhookWindowsHookEx(hook);
        };
        std::thread::Builder::new().name("keys".into()).spawn(run).ok()?;
        Some(Ears { said, thread: started.recv().ok()?? })
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// The panel on the screen.
struct Sheet {
    layer: Layer,
    /// What was behind it when it came, and the pixel of the display with which that begins.
    behind: Backdrop,
    at: (i32, i32),
    glass: Canvas,
    canvas: Canvas,
}

impl Sheet {
    fn new(ui: &Switcher, origin: (i32, i32), k: f32) -> Option<Sheet> {
        let (at, (w, h)) = place(ui, (0, 0), k);
        let shot = window::capture(at.0 + origin.0, at.1 + origin.1, w, h);
        let behind = Backdrop::new(w as usize, h as usize, &shot, BLUR * k);
        let mut s = Sheet { layer: Layer::new(w!("Orchard Switcher")).ok()?, behind, at, glass: Canvas::new(1, 1), canvas: Canvas::new(1, 1) };
        s.pour(ui, k);
        Some(s)
    }

    /// Makes the glass anew, for another number of icons.
    fn pour(&mut self, ui: &Switcher, k: f32) {
        let (_, (w, h)) = place(ui, (0, 0), k);
        (self.glass, self.canvas) = (Canvas::new(w, h), Canvas::new(w, h));
        ui.paint_glass(&mut self.glass, &self.behind, (self.at.0 as f32, self.at.1 as f32), k);
    }
}

/// Where the window of the panel is on the desktop, and how large, in pixels.
fn place(ui: &Switcher, origin: (i32, i32), k: f32) -> ((i32, i32), (i32, i32)) {
    let win = ui.window();
    (((win.x * k).round() as i32 + origin.0, (win.y * k).round() as i32 + origin.1), ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32))
}

struct Open {
    round: u32,
    /// The number of the display it is on: the one that was in use when it came.
    display: usize,
    ui: Switcher,
    sheet: Option<Sheet>,
}

/// Everything about the switcher that stays while it is closed.
pub struct Host {
    ears: Option<Ears>,
    order: Order,
    open: Option<Open>,
    /// The keys for the windows of one program; none over a game, or when another program has them.
    keys: Vec<HotKey>,
    listens: bool,
    dock: HWND,
}

impl Host {
    pub fn new(dock: HWND, wanted: bool) -> Host {
        // A test runs while someone types on this computer: it must not listen to that.
        let ears = if wanted && !cfg!(test) { Ears::new(dock.0 as isize) } else { None };
        Host { ears, order: Order::default(), open: None, keys: Vec::new(), listens: false, dock }
    }

    pub fn owns(&self, window: isize) -> bool {
        self.open.as_ref().and_then(|o| o.sheet.as_ref()).is_some_and(|s| s.layer.id() == window)
    }

    pub fn display(&self) -> Option<usize> {
        self.open.as_ref().map(|o| o.display)
    }

    pub fn has_key(&self, id: i32) -> bool {
        WINDOWS.iter().any(|w| w.0 == id)
    }

    /// Takes it off the screen at once.
    pub fn drop_now(&mut self) {
        if let Some(o) = self.open.take() {
            end(o.round);
        }
    }

    /// Has the keys for windows as long as nobody else wants the display for itself.
    fn listen(&mut self) {
        let wanted = self.ears.is_some() && !full::is_left_alone();
        if std::mem::replace(&mut self.listens, wanted) != wanted {
            let key = |(id, combo): &(i32, &str)| HotKey::new(self.dock, *id, Combo::parse(combo)?);
            self.keys = if wanted { WINDOWS.iter().filter_map(key).collect() } else { Vec::new() };
        }
    }
}

/// From now on the keys are again what they are for everybody, unless another round has begun.
fn end(round: u32) {
    let _ = ROUND.compare_exchange(round, 0, SeqCst, SeqCst);
}

/// The windows of a program that come to the front with it, the one that was used last first. Those in the Dock stay
/// there, unless there are no others: then it is the last one.
fn windows_to_bring(all: &[apps::Window]) -> Vec<isize> {
    let open: Vec<isize> = all.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
    if open.is_empty() { all.first().map(|w| w.hwnd).into_iter().collect() } else { open }
}

/// The next window of a program after this one, or the one before. They keep their order, so that all of them come up.
fn window_after(all: &[apps::Window], front: isize, back: bool) -> Option<isize> {
    let mut open: Vec<isize> = all.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
    open.sort_unstable();
    let i = open.iter().position(|w| *w == front)?;
    let n = open.len();
    (n > 1).then(|| open[(i + if back { n - 1 } else { 1 }) % n])
}

impl Desk {
    /// Something about the programs or the window in front is new.
    pub(super) fn tell_the_switcher(&mut self) {
        let s = &self.snapshot;
        let Some(o) = &mut self.switcher.open else {
            return s.front.iter().for_each(|f| self.switcher.order.front(f));
        };
        if o.ui.is_closing() {
            return;
        }
        // It may be on another display than the one that is in use by now.
        let k = self.displays.list().get(o.display).map_or(self.k, |d| d.k);
        match o.ui.keep(|id| s.apps.iter().any(|a| a.id == id)) {
            Some(true) => o.sheet.iter_mut().for_each(|s| s.pour(&o.ui, k)),
            Some(false) => {}
            None => self.switcher.drop_now(),
        }
    }

    /// Takes what the keys have said and moves the panel on. Returns whether there is one.
    pub(super) fn run_switcher(&mut self, at: (f32, f32), dt: f32) -> bool {
        self.switcher.listen();
        let mut new = false;
        while let Some((round, what)) = self.switcher.ears.as_ref().and_then(|e| e.said.try_recv().ok()) {
            HEARD.fetch_add(1, SeqCst);
            new |= self.obey(round, what);
        }
        let k = self.k;
        let Some(o) = &mut self.switcher.open else { return false };
        if !o.ui.is_closing() {
            // Alt can be let go where the keys are not heard, for example on the page that asks for a password.
            if !held(VK_MENU) {
                self.switch();
                return true;
            }
            if o.sheet.is_none() {
                o.sheet = Sheet::new(&o.ui, self.origin, k);
            }
        }
        // Getting ready took longer than a frame, but the first one is an ordinary one.
        o.ui.step(if new { dt.min(0.007) } else { dt });
        o.ui.point(at);
        if o.ui.gone() {
            self.switcher.open = None;
            return true;
        }
        if let Some(s) = o.sheet.as_mut().filter(|_| o.ui.is_shown()) {
            s.layer.set_alpha((o.ui.opacity() * 255.0).round() as u8);
            if o.ui.is_stale() {
                s.canvas.px.copy_from_slice(&s.glass.px);
                o.ui.paint(&mut s.canvas, &mut self.text, k);
                let (x, y) = place(&o.ui, self.origin, k).0;
                s.layer.show(&s.canvas, x, y);
            }
        }
        true
    }

    /// Does what a key has said. Returns whether a round has begun with it.
    fn obey(&mut self, round: u32, what: Say) -> bool {
        let there = self.switcher.open.as_mut().filter(|o| o.round == round && !o.ui.is_closing());
        match (what, there) {
            (Say::Walk { back, held }, Some(o)) => o.ui.walk(back, held),
            (Say::Walk { back, .. }, None) => {
                self.begin_round(round, back);
                return true;
            }
            (Say::Cancel, Some(_)) => self.let_switcher_go(),
            (Say::Go, Some(_)) => self.switch(),
            (Say::Quit, Some(o)) => {
                let id = o.ui.chosen().to_string();
                actions::close(&self.windows_of(&id));
            }
            (Say::Hide, Some(o)) => {
                let id = o.ui.chosen().to_string();
                self.put_away(&self.windows_of(&id));
            }
            (_, None) => {}
        }
        false
    }

    fn begin_round(&mut self, round: u32, back: bool) {
        self.switcher.drop_now();
        // Nothing of it may be in the glass.
        self.clear_the_screen();
        let s = &self.snapshot;
        s.front.iter().for_each(|f| self.switcher.order.front(f));
        let order = &self.switcher.order;
        let mut all: Vec<&apps::Running> = s.apps.iter().collect();
        if all.iter().any(|a| order.place(&a.id) == usize::MAX) {
            // Who was not in front since Orchard began comes as its windows lie on each other.
            let stack = apps::stacked(false);
            let depth = |a: &apps::Running| stack.iter().position(|w| a.windows.iter().any(|o| o.hwnd == w.hwnd)).unwrap_or(usize::MAX);
            all.sort_by_cached_key(|a| depth(a));
        }
        all.sort_by_key(|a| order.place(&a.id));
        // Over the desktop there is nothing to come from: then it begins with the first one.
        let first = all.first().is_some_and(|a| Some(&a.id) == s.front.as_ref()) as usize;
        let app = |a: &&apps::Running| {
            let look = s.looks.get(&a.id);
            App { id: a.id.clone(), name: look.map_or_else(|| apps::stem(&a.id), |l| l.name.clone()), icon: look.and_then(|l| l.icon.clone()) }
        };
        let screen = self.points();
        let ui = Switcher::new(all.iter().map(app).collect(), if back { usize::MAX } else { first }, screen);
        self.switcher.open = ui.map(|mut ui| {
            ui.dark = s.dark;
            Open { round, display: self.displays.here(), ui, sheet: None }
        });
        if self.switcher.open.is_none() {
            end(round);
        }
    }

    /// To what is chosen.
    fn switch(&mut self) {
        let Some(id) = self.switcher.open.as_ref().map(|o| o.ui.chosen().to_string()) else { return };
        self.let_switcher_go();
        let windows = self.snapshot.apps.iter().find(|a| a.id == id).map_or_else(Vec::new, |a| windows_to_bring(&a.windows));
        // The next keys may come before the news about the window in front.
        self.switcher.order.front(&id);
        self.close_mission(windows.first().copied());
        if !windows.is_empty() {
            allow_to_front();
            self.bring(&windows);
        }
    }

    fn let_switcher_go(&mut self) {
        let Some(o) = &mut self.switcher.open else { return };
        end(o.round);
        o.ui.close();
        o.sheet.iter().for_each(|s| s.layer.let_clicks_through());
        // Whoever has turned the animations of Windows off sees none here either.
        if !genie::is_wanted() {
            self.switcher.open = None;
        }
    }

    pub(super) fn on_switcher(&mut self, input: Input, at: (f32, f32)) {
        if input == Input::LeftUp && self.switcher.open.as_mut().is_some_and(|o| o.ui.click(at)) {
            self.switch();
        }
    }

    /// The key above Tab: to another window of the program in front.
    pub(super) fn other_window(&mut self, key: i32) {
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let app = self.snapshot.apps.iter().find(|a| a.windows.iter().any(|w| w.hwnd == front));
        if let Some(w) = app.and_then(|a| window_after(&a.windows, front, key == WINDOWS[1].0)) {
            allow_to_front();
            self.bring(&[w]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // None of these tests listens to the keyboard: whoever works at this computer would notice.

    #[test]
    fn the_panel_keeps_the_scale_of_its_display() {
        use crate::win::displays::tests::{MAIN, NEXT, Stand, turn};
        use crate::win::worker::Snapshot;
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        let seen = |ids: &[&str], window: isize, display: isize| {
            let apps = ids.iter().map(|id| apps::Running { id: (*id).into(), windows: windows(&[(window, false)]) }).collect();
            Snapshot { apps, front_window: window, front_display: display, front: Some(ids[0].into()), ..Snapshot::default() }
        };
        s.desk.take_snapshot(seen(&["a", "b", "c"], 10, 1));
        s.desk.begin_round(5, false);
        let (origin, k) = (s.desk.origin, s.desk.k);
        let o = s.desk.switcher.open.as_mut().unwrap();
        o.sheet = Sheet::new(&o.ui, origin, k);
        // One of them ends, and what is in front now is on the other display.
        s.desk.take_snapshot(seen(&["b", "c"], 20, 2));
        assert!(s.desk.k == NEXT.k);
        let o = s.desk.switcher.open.as_ref().unwrap();
        let (sheet, (_, size)) = (o.sheet.as_ref().unwrap(), place(&o.ui, (0, 0), MAIN.k));
        assert_eq!(((sheet.canvas.w, sheet.canvas.h), (sheet.glass.w, sheet.glass.h)), (size, size));
    }

    fn windows(all: &[(isize, bool)]) -> Vec<apps::Window> {
        all.iter().map(|(hwnd, minimized)| apps::Window { hwnd: *hwnd, title: String::new(), minimized: *minimized }).collect()
    }

    #[test]
    fn what_lies_in_the_dock_stays_there() {
        assert_eq!(windows_to_bring(&windows(&[(5, true), (3, false), (9, false)])), [3, 9]);
        assert_eq!(windows_to_bring(&windows(&[(5, true), (3, true)])), [5]);
        assert!(windows_to_bring(&[]).is_empty());
    }

    #[test]
    fn the_windows_of_a_program_come_one_after_the_other() {
        // They are told as they lie on each other, and that changes with every step.
        let (mut all, mut seen, mut front) = (windows(&[(7, false), (3, false), (8, true), (5, false)]), vec![7], 7);
        for _ in 0..3 {
            front = window_after(&all, front, false).unwrap();
            let i = all.iter().position(|w| w.hwnd == front).unwrap();
            let w = all.remove(i);
            all.insert(0, w);
            seen.push(front);
        }
        assert_eq!(seen, [7, 3, 5, 7]);
        assert_eq!((window_after(&all, 7, true), window_after(&all, 8, false)), (Some(5), None));
        assert_eq!(window_after(&windows(&[(7, false), (8, true)]), 7, false), None);
    }

    #[test]
    fn only_a_few_keys_mean_anything() {
        let mine: Vec<u16> = (0..256).filter(|k| stroke_of(VIRTUAL_KEY(*k), 0).is_some()).collect();
        let want = [VK_TAB, VK_MENU, VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_H, VK_Q, VK_LMENU, VK_RMENU, VK_OEM_3].map(|k| k.0);
        assert_eq!(mine, want);
        assert_eq!((stroke_of(VK_OEM_5, 0x29), stroke_of(NOBODY, 0)), (Some(Stroke::Grave), None));
        for (id, combo) in WINDOWS {
            assert!(Combo::parse(combo).is_some(), "{id}");
        }
    }

    /// The keys as Windows would tell of them, without the hook itself and without pressing anything.
    #[test]
    fn keys_that_mean_nothing_go_on_at_once() {
        let event = |key: VIRTUAL_KEY, flags: u32, time: u32| KBDLLHOOKSTRUCT { vkCode: key.0 as u32, scanCode: 0, flags: KBDLLHOOKSTRUCT_FLAGS(flags), time, dwExtraInfo: 0 };
        // Nothing is on: letters, Alt by itself and Tab without Alt belong to everybody.
        for (s, k) in [(Stroke::Quit, VK_Q), (Stroke::Alt, VK_LMENU), (Stroke::Tab, VK_TAB), (Stroke::Escape, VK_ESCAPE)] {
            assert!(!take(s, &event(k, 0, 10)) && !take(s, &event(k, LLKHF_UP.0, 20)), "{s:?}");
        }
        assert!(KEYS.get().is_idle() && ROUND.load(SeqCst) == 0);
        // Tab went down for the switcher and came up where nobody heard it. The next one is an ordinary key.
        let mut keys = Keys::NONE;
        decide(&mut keys, Stroke::Tab, true, Held { alt: true, ..Held::default() }, || true);
        keys.on = false;
        KEYS.set(keys);
        OURS.set(1000);
        assert!(!take(Stroke::Tab, &event(VK_TAB, 0, 1000 + REPEAT + 1)));
        assert!(KEYS.get().is_idle());
        // Soon after it is the same key that is still held, and it goes away with it.
        KEYS.set(keys);
        assert!(take(Stroke::Tab, &event(VK_TAB, 0, 1100)) && take(Stroke::Tab, &event(VK_TAB, LLKHF_UP.0, 1200)));
        assert!(KEYS.get().is_idle());
    }
}
