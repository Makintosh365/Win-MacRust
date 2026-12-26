//! The menus of the program in front, for the menu bar.
//!
//! A program with a classic menu has handed that to Windows, which tells everybody what is in it. Many fill a menu only
//! when it opens: they are told that it does, as Windows itself would tell them, and afterwards that it has closed. What
//! was chosen reaches the program as the same message that its own menu would send.
//!
//! A thread of its own does all this, because a program may take its time or hang. None of it waits without a limit, and
//! what the menus say is kept only for as long as the program is in front.
//!
//! Programs that draw their menus themselves tell screen readers only the titles; what is in a menu exists for them once it
//! is open on the screen (see `docs/parts/menus.md`). They keep the fixed menus.

use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

use super::{Command, Desk, apps, window};
use crate::ui::bar::{self, Part, Title};
use crate::ui::menu::Item;
use crate::ui::t;

/// So long a program may take until a menu is ready. After that it is shown as it is.
const LIMIT: Duration = Duration::from_millis(250);
/// One that needs longer is looked at again so often and for so long.
const LATER: Duration = Duration::from_millis(80);
const PATIENCE: Duration = Duration::from_secs(3);
/// A program that has just started may get its menu only after its window: it is looked at again.
const AGAIN: [Duration; 2] = [Duration::from_millis(400), Duration::from_millis(2000)];
/// More rows than this are not a menu for people.
const MOST: u32 = 500;

/// Where a row of a menu is: the menu, its place in that, its number, and the menu that opens from it, or zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    menu: isize,
    at: u32,
    id: u32,
    sub: isize,
}

/// The titles of the window in front, and the window that they belong to: that may be another one, which has opened it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    front: isize,
    window: isize,
    titles: Vec<(Title, Row)>,
}

enum Ask {
    /// The menu of a row is about to open. The number comes back with what is in it.
    Open(u32, isize, Row),
    Choose(isize, Row),
    /// All menus of the program are closed.
    Close,
}

enum Told {
    Titles(Found),
    Rows(u32, Row, Vec<Item<Row>>),
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

fn hmenu(m: isize) -> HMENU {
    HMENU(m as *mut _)
}

// ---- what Windows knows of a menu

/// The text of a row and the keys at its end, without the marks for the letters that open it.
fn words(raw: &str) -> (String, String) {
    let clean = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
    let (text, keys) = raw.split_once(['\t', '\u{8}']).unwrap_or((raw, ""));
    let mut name = String::new();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        // Languages without letters of their own have the letter behind the name: "Datei(&D)".
        if c == '(' && rest.peek() == Some(&'&') {
            let mut mark = rest.clone();
            if let (Some('&'), Some(_), Some(')')) = (mark.next(), mark.next(), mark.next()) {
                rest = mark;
                continue;
            }
        }
        if c == '&' {
            name.extend(rest.next());
        } else {
            name.push(c);
        }
    }
    (clean(&name).replace("...", "…"), clean(keys))
}

struct Entry {
    text: String,
    keys: String,
    separator: bool,
    checked: bool,
    dead: bool,
    row: Row,
}

fn entry(menu: isize, at: u32) -> Option<Entry> {
    let mut buf = [0u16; 512];
    let mut i = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING,
        dwTypeData: PWSTR(buf.as_mut_ptr()),
        cch: buf.len() as u32,
        ..Default::default()
    };
    unsafe { GetMenuItemInfoW(hmenu(menu), at, true, &mut i).ok()? };
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len()).min(i.cch as usize);
    let (text, keys) = words(&String::from_utf16_lossy(&buf[..end]));
    let row = Row { menu, at, id: i.wID, sub: i.hSubMenu.0 as isize };
    Some(Entry { text, keys, separator: i.fType.0 & MFT_SEPARATOR.0 != 0, checked: i.fState.0 & MFS_CHECKED.0 != 0, dead: i.fState.0 & MFS_DISABLED.0 != 0, row })
}

fn entries(menu: isize) -> impl Iterator<Item = Entry> {
    let n = unsafe { GetMenuItemCount(Some(hmenu(menu))) }.clamp(0, MOST as i32) as u32;
    (0..n).filter_map(move |at| entry(menu, at))
}

/// The titles on the menu bar of a window. What has no text belongs to a window inside of it that fills it, and is a
/// picture.
fn titles(menu: isize) -> Vec<(Title, Row)> {
    entries(menu).filter(|e| !e.separator && !e.text.is_empty()).map(|e| (Title { text: e.text, opens: e.row.sub != 0, dead: e.dead }, e.row)).collect()
}

/// The rows of a menu. With `alive` false they can only be read: the program does not listen now.
fn rows(menu: isize, alive: bool) -> Vec<Item<Row>> {
    let mut all: Vec<Item<Row>> = Vec::new();
    let mut silent = false;
    for e in entries(menu) {
        if e.separator {
            if all.last().is_some_and(|l| !l.is_separator()) {
                all.push(Item::separator());
            }
            continue;
        }
        if e.text.is_empty() {
            silent = true;
            continue;
        }
        let row = if e.dead || !alive && e.row.sub == 0 {
            Item::dead(e.text)
        } else if e.row.sub != 0 {
            Item::leading(e.text, e.row)
        } else {
            Item::new(e.text, e.row)
        };
        all.push(row.hint(e.keys).checked(e.checked));
    }
    while all.last().is_some_and(|l| l.is_separator()) {
        all.pop();
    }
    if all.is_empty() {
        // A program that paints its rows itself does not have to tell their text.
        all.push(Item::dead(if silent { t("Видно только в окне программы", "Only Seen in the Window") } else { t("Пусто", "Empty") }));
    }
    all
}

/// The window whose menu belongs to the one in front, with its titles. A question or a palette has none, but the window
/// that has opened it does.
fn find(front: HWND) -> Option<(HWND, Vec<(Title, Row)>)> {
    let mut h = front;
    for _ in 0..4 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if h.is_invalid() || pid == 0 || pid == std::process::id() || !apps::listens(pid) {
            return None;
        }
        let menu = unsafe { GetMenu(h) };
        let titles = if menu.is_invalid() { Vec::new() } else { titles(menu.0 as isize) };
        if !titles.is_empty() {
            return Some((h, titles));
        }
        h = unsafe { GetWindow(h, GW_OWNER) }.ok()?;
    }
    None
}

// ---- opening and choosing

/// The menus of a program that are open, as far as the program knows.
struct Session {
    window: isize,
    bar: isize,
    /// It wants to know the place of what is chosen and not its number.
    by_place: bool,
    alive: bool,
    /// It was told that its menu is about to be used.
    begun: bool,
    /// From the first to the last.
    opened: Vec<isize>,
}

impl Session {
    fn new(window: isize) -> Option<Session> {
        unsafe {
            let h = hwnd(window);
            let bar = GetMenu(h);
            if !IsWindow(Some(h)).as_bool() || bar.is_invalid() {
                return None;
            }
            let mut info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, ..Default::default() };
            let by_place = GetMenuInfo(bar, &mut info).is_ok() && info.dwStyle.0 & MNS_NOTIFYBYPOS.0 != 0;
            // While it asks something the window behind the question takes nothing, and its menu must not either.
            let alive = IsWindowEnabled(h).as_bool() && !IsHungAppWindow(h).as_bool();
            Some(Session { window, bar: bar.0 as isize, by_place, alive, begun: false, opened: Vec::new() })
        }
    }

    /// Tells the program something and waits until it is done with that, but not longer than until then.
    fn ask(&self, message: u32, menu: isize, more: isize, until: Instant) -> bool {
        let left = until.saturating_duration_since(Instant::now()).as_millis() as u32;
        left > 0 && unsafe { SendMessageTimeoutW(hwnd(self.window), message, WPARAM(menu as usize), LPARAM(more), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, left, None) }.0 != 0
    }

    /// Tells the program that all menus from this one on are closed, the last one first. This never waits.
    fn close_from(&mut self, i: usize) {
        for menu in self.opened.drain(i.min(self.opened.len())..).rev() {
            let _ = unsafe { SendNotifyMessageW(hwnd(self.window), WM_UNINITMENUPOPUP, WPARAM(menu as usize), LPARAM(0)) };
        }
    }

    /// Opens the menu of a row and returns what is in it, and whether the program was ready in time.
    fn open(&mut self, row: Row, limit: Duration) -> (Vec<Item<Row>>, bool) {
        self.close_from(self.opened.iter().position(|m| *m == row.menu).map_or(0, |i| i + 1));
        let until = Instant::now() + limit;
        let mut heard = true;
        if self.alive {
            if !std::mem::replace(&mut self.begun, true) {
                heard = self.ask(WM_INITMENU, self.bar, 0, until);
            }
            // One that has not answered in time may still hear it later: then it also has to hear the end of it.
            self.opened.push(row.sub);
            heard = heard && self.ask(WM_INITMENUPOPUP, row.sub, row.at as isize, until);
            self.alive = heard || !unsafe { IsHungAppWindow(hwnd(self.window)) }.as_bool();
        }
        (rows(row.sub, self.alive), heard)
    }

    /// Does what the row would do in the program's own menu: that is closed by then.
    fn choose(mut self, row: Row) {
        // The program may have changed its menu since the row was read.
        let same = unsafe { GetMenu(hwnd(self.window)) }.0 as isize == self.bar && entry(row.menu, row.at).is_some_and(|e| e.row == row && !e.dead);
        self.close_from(0);
        if !same || !self.alive {
            return;
        }
        let (message, wp, lp) = if self.by_place { (WM_MENUCOMMAND, row.at as usize, row.menu) } else { (WM_COMMAND, row.id as usize & 0xffff, 0) };
        let _ = unsafe { PostMessageW(Some(hwnd(self.window)), message, WPARAM(wp), LPARAM(lp)) };
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close_from(0);
    }
}

// ---- the thread

thread_local! {
    /// Another window has come to the front.
    static CAME: Cell<bool> = const { Cell::new(true) };
}

unsafe extern "system" fn came(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    CAME.set(true);
}

/// Looks at every window that comes to the front and does what it is asked until nobody asks any more.
fn work(asked: &Receiver<Ask>, tell: impl Fn(Told) -> bool) {
    let mut session: Option<Session> = None;
    let mut last = Found::default();
    // When the window in front has come there, and how often it was looked at since.
    let (mut since, mut looks) = (Instant::now(), AGAIN.len());
    // The menu of a program that was not ready in time, what was in it, and when that began.
    let mut late: Option<(u32, Row, Vec<Item<Row>>, Instant)> = None;
    loop {
        loop {
            match asked.try_recv() {
                Ok(Ask::Open(number, window, row)) => {
                    if session.as_ref().is_none_or(|s| s.window != window) {
                        // The one before hears first that it is over.
                        drop(session.take());
                        session = Session::new(window);
                    }
                    let (rows, ready) = session.as_mut().map_or_else(|| (vec![Item::dead(t("Пусто", "Empty"))], true), |s| s.open(row, LIMIT));
                    late = (!ready).then(|| (number, row, rows.clone(), Instant::now()));
                    if !tell(Told::Rows(number, row, rows)) {
                        return;
                    }
                }
                Ok(Ask::Choose(window, row)) => {
                    late = None;
                    if let Some(s) = session.take().filter(|s| s.window == window).or_else(|| Session::new(window)) {
                        s.choose(row);
                    }
                }
                Ok(Ask::Close) => (session, late) = (None, None),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if let (Some((number, row, before, began)), Some(s)) = (&mut late, &session) {
            let now = rows(row.sub, s.alive);
            if now != *before {
                *before = now.clone();
                if !tell(Told::Rows(*number, *row, now)) {
                    return;
                }
            }
            if began.elapsed() > PATIENCE {
                late = None;
            }
        }
        let new = CAME.replace(false);
        if new {
            (since, looks) = (Instant::now(), 0);
        }
        let due = AGAIN.get(looks).is_some_and(|a| since.elapsed() >= *a);
        if new || due {
            looks += due as usize;
            let front = unsafe { GetForegroundWindow() };
            let (window, titles) = find(front).map_or((0, Vec::new()), |(h, t)| (h.0 as isize, t));
            let now = Found { front: front.0 as isize, window, titles };
            if now != last {
                last = now.clone();
                if !tell(Told::Titles(now)) {
                    return;
                }
            }
        }
        let rest = AGAIN.get(looks).map_or(INFINITE, |a| a.saturating_sub(since.elapsed()).as_millis() as u32 + 1);
        let rest = if late.is_some() { rest.min(LATER.as_millis() as u32) } else { rest };
        unsafe {
            MsgWaitForMultipleObjectsEx(None, rest, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    return;
                }
                DispatchMessageW(&m);
            }
        }
    }
}

const INFINITE: u32 = u32::MAX;

// ---- the menu bar

/// What the menu bar knows of the program in front.
pub struct Host {
    /// The way to the thread; `None` when the user wants the fixed menus.
    line: Option<(Sender<Ask>, u32)>,
    told: Receiver<Told>,
    /// What was told last, whether the bar has not looked at it yet, and what the bar shows of it.
    found: Found,
    fresh: bool,
    used: Found,
    /// The window whose titles the bar shows, or for which it shows the fixed ones.
    shown: isize,
    /// The number of the display whose bar that is.
    display: usize,
    /// How often a menu was asked for.
    number: u32,
    /// The title that was clicked, where it is, and the number under which its menu was asked for. That opens as soon as
    /// it is known what is in it.
    title: Option<(Part, f32, u32)>,
    /// That is not the case yet.
    waits: bool,
    /// The row whose branch was asked for.
    asked: Option<Row>,
    /// The program believes that a menu of it is open.
    open: bool,
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some((_, thread)) = self.line.take() {
            let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Host {
    /// `dock` is the window that is woken when there is something new.
    pub fn new(dock: isize, wanted: bool) -> Host {
        let (send, told) = channel();
        let line = wanted.then(|| Host::start(dock, send)).flatten();
        Host { line, told, found: Found::default(), fresh: false, used: Found::default(), shown: 0, display: 0, number: 0, title: None, waits: false, asked: None, open: false }
    }

    fn start(dock: isize, send: Sender<Told>) -> Option<(Sender<Ask>, u32)> {
        let (ask, asked) = channel();
        let (ready, started) = channel();
        let tell = move |t| {
            let heard = send.send(t).is_ok();
            heard && unsafe { PostMessageW(Some(hwnd(dock)), window::WM_NEWS, WPARAM(0), LPARAM(0)) }.is_ok()
        };
        let run = move || {
            let hook = unsafe {
                // The queue has to be there before anybody posts to it.
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                let _ = ready.send(GetCurrentThreadId());
                SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(came), 0, 0, WINEVENT_OUTOFCONTEXT)
            };
            work(&asked, tell);
            let _ = unsafe { UnhookWinEvent(hook) };
        };
        std::thread::Builder::new().name("menus".into()).spawn(run).ok()?;
        Some((ask, started.recv().ok()?))
    }

    fn send(&self, a: Ask) {
        if let Some((ask, thread)) = &self.line
            && ask.send(a).is_ok()
        {
            let _ = unsafe { PostThreadMessageW(*thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }

    fn open(&mut self, row: Row) {
        self.open = true;
        self.number = self.number.wrapping_add(1);
        self.send(Ask::Open(self.number, self.used.window, row));
    }

    /// Does what a row of the program does.
    pub fn choose(&mut self, row: Row) {
        (self.open, self.asked) = (false, None);
        self.send(Ask::Choose(self.used.window, row));
    }

    /// The titles for a window that is in front, once they are known. `None` leaves the bar as it is: the news about the
    /// next window may be here before the bar has heard of it.
    fn titles_for(&mut self, front: isize) -> Option<(Vec<Title>, bool)> {
        let known = self.found.front == front;
        let before = std::mem::replace(&mut self.shown, front);
        if before == front && !(known && self.fresh) {
            return None;
        }
        self.fresh &= !known;
        self.used = if known { self.found.clone() } else { Found::default() };
        Some((self.used.titles.iter().map(|t| t.0.clone()).collect(), before == front))
    }
}

/// Whether a window is one of the panels of Orchard, such as Spotlight.
fn is_panel(window: isize) -> bool {
    apps::class_of(hwnd(window)) == "OrchardLayer"
}

/// The row of another program that a command is.
fn row_of(c: &Command) -> Option<Row> {
    match c {
        Command::Own(r) => Some(*r),
        _ => None,
    }
}

impl Desk {
    /// Takes what the thread has found out, and asks for what the open menus need next.
    pub(super) fn run_own_menus(&mut self) {
        while let Ok(told) = self.menus.told.try_recv() {
            match told {
                Told::Titles(f) => (self.menus.found, self.menus.fresh) = (f, true),
                Told::Rows(number, row, rows) => self.take_rows(number, row, rows.into_iter().map(|i| i.map(Command::Own)).collect()),
            }
        }
        if self.menus.title.is_some_and(|w| self.bar.open != Some(w.0)) {
            (self.menus.title, self.menus.waits) = (None, false);
        }
        let mine = matches!(self.bar.open, Some(Part::Own(_) | Part::More)) && (self.menu.is_some() || self.menus.waits);
        if self.menus.open && !mine {
            (self.menus.open, self.menus.asked) = (false, None);
            self.menus.send(Ask::Close);
        }
        // The bar of another display is in use now: it has not been told yet.
        if std::mem::replace(&mut self.menus.display, self.displays.bar) != self.displays.bar {
            self.menus.shown = 0;
        }
        // Nothing changes under a menu that is open, nor for a panel of Orchard that only has the keyboard for a while.
        let front = self.snapshot.front_window;
        if self.bar.open.is_none()
            && (front == self.menus.shown || self.prefs.is_front(front) || !is_panel(front))
            && let Some((titles, softly)) = self.menus.titles_for(front)
        {
            self.bar_dirty |= self.bar.set_own(titles, softly, &mut self.text);
        }
        self.ask_for_branch();
    }

    fn ask_for_branch(&mut self) {
        let Some(m) = self.menu.as_mut().filter(|_| !self.menus.waits) else { return };
        let Some((m, row)) = m.menus().iter_mut().find_map(|m| m.lacks().and_then(row_of).map(|r| (m, r))) else { return };
        if self.menus.asked != Some(row) {
            // The program hears that the branch of the row before is closed: what was in it does not count any more.
            m.forget_but(|c| row_of(c) == Some(row));
            self.menus.asked = Some(row);
            self.menus.open(row);
        }
    }

    /// The rows of a menu have come: of the title that was clicked, or of a branch.
    fn take_rows(&mut self, number: u32, row: Row, items: Vec<Item<Command>>) {
        if let Some((part, x, _)) = self.menus.title.filter(|w| w.2 == number) {
            // Also when it is open already: the program was late and has more in it now.
            if self.bar.open == Some(part) {
                self.open_menu(items, x, bar::HEIGHT + 2.0, false);
                self.bar.open = Some(part);
                self.bar_dirty = true;
            }
            self.menus.waits = false;
        } else if let Some(m) = &mut self.menu {
            self.menus.asked.take_if(|r| *r == row);
            m.fill(|c| row_of(c) == Some(row), &items, &mut self.text);
        }
    }

    /// Opens the menu of a title that the program in front has given itself. `false` for any other title.
    pub(super) fn open_own(&mut self, part: Part, x: f32) -> bool {
        let Part::Own(i) = part else { return false };
        let Some((title, row)) = self.menus.used.titles.get(i as usize).cloned().filter(|t| !t.0.dead) else { return true };
        if !title.opens {
            self.close_menu();
            self.bar.flash(part);
            self.bar_dirty = true;
            self.menus.choose(row);
            return true;
        }
        // From one title to the next the menu before stays until the new one is there. Anything else goes at once.
        if self.menu.is_none() || !self.bar.open.is_some_and(Part::has_menu) {
            self.clear_the_screen();
        }
        self.menus.open(row);
        (self.menus.title, self.menus.waits, self.menus.asked) = (Some((part, x, self.menus.number)), true, None);
        self.bar.open = Some(part);
        self.bar_dirty = true;
        true
    }

    /// The menu of the titles that have no room on the bar.
    pub(super) fn hidden_menus(&self) -> Vec<Item<Command>> {
        let row = |(part, name): &(Part, String)| match part {
            Part::Own(i) => match self.menus.used.titles.get(*i as usize) {
                Some((title, row)) if title.opens && !title.dead => Item::leading(name.clone(), Command::Own(*row)),
                Some((title, row)) if !title.dead => Item::new(name.clone(), Command::Own(*row)),
                _ => Item::dead(name.clone()),
            },
            _ => Item::dead(name.clone()).with(self.bar_menu(*part)),
        };
        self.bar.hidden().iter().map(row).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, Once};

    use windows::core::{PCWSTR, w};

    use super::*;

    #[test]
    fn the_text_of_a_row_is_told_from_its_keys() {
        let two = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(words("&Открыть...\tCtrl+O"), two("Открыть…", "Ctrl+O"));
        assert_eq!(words("Save && &Quit"), two("Save & Quit", ""));
        assert_eq!(words("ファイル(&F)"), two("ファイル", ""));
        assert_eq!(words("Options (&more)"), two("Options (more)", ""));
        assert_eq!(words("  Вид\u{8}F5 "), two("Вид", "F5"));
        assert_eq!(words("&"), two("", ""));
    }

    /// What a window of the test has heard about its menu, by window.
    static HEARD: Mutex<Vec<(isize, u32, usize, isize)>> = Mutex::new(Vec::new());

    fn heard(window: isize) -> Vec<(u32, usize, isize)> {
        HEARD.lock().unwrap().iter().filter(|h| h.0 == window).map(|h| (h.1, h.2, h.3)).collect()
    }

    const LATE: u32 = 700;

    unsafe extern "system" fn program(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if [WM_INITMENU, WM_INITMENUPOPUP, WM_UNINITMENUPOPUP, WM_COMMAND, WM_MENUCOMMAND].contains(&m) {
            HEARD.lock().unwrap().push((h.0 as isize, m, wp.0, lp.0));
            // One menu of the window is filled when it opens and empty again afterwards.
            unsafe {
                let menu = HMENU(wp.0 as *mut _);
                if m == WM_INITMENUPOPUP && GetMenuItemCount(Some(menu)) == 0 {
                    std::thread::sleep(Duration::from_millis(GetWindowLongPtrW(h, GWLP_USERDATA) as u64));
                    let _ = AppendMenuW(menu, MF_STRING, LATE as usize, w!("Недавний файл"));
                } else if m == WM_UNINITMENUPOPUP && GetMenuItemID(menu, 0) == LATE {
                    let _ = DeleteMenu(menu, 0, MF_BYPOSITION);
                }
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(h, m, wp, lp) }
    }

    /// A window that is never shown, on a thread that is there for it. One that is `deaf` never takes a message.
    struct Program {
        window: isize,
        thread: u32,
        wake: Sender<()>,
        work: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for Program {
        fn drop(&mut self) {
            let _ = self.wake.send(());
            let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = self.work.take().map(|w| w.join());
        }
    }

    /// The menu bar: "Файл" with an ordinary menu, "Правка" that is empty until it opens, and one without a menu.
    unsafe fn classic(by_place: bool) -> HMENU {
        unsafe {
            let (bar, file, recent, sizes) = (CreateMenu().unwrap(), CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap());
            let add = |m: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: PCWSTR| AppendMenuW(m, flags, id, text).unwrap();
            add(sizes, MF_STRING | MF_CHECKED, 21, w!("&Большой"));
            add(sizes, MF_STRING, 22, w!("&Малый"));
            add(file, MF_SEPARATOR, 0, PCWSTR::null());
            add(file, MF_STRING, 11, w!("&Открыть...\tCtrl+O"));
            add(file, MF_SEPARATOR, 0, PCWSTR::null());
            add(file, MF_SEPARATOR, 0, PCWSTR::null());
            add(file, MF_STRING | MF_GRAYED, 12, w!("&Сохранить\tCtrl+S"));
            add(file, MF_POPUP, sizes.0 as usize, w!("&Размер"));
            add(file, MF_POPUP, recent.0 as usize, w!("&Недавние"));
            add(file, MF_OWNERDRAW, 13, PCWSTR(std::ptr::without_provenance(7)));
            add(file, MF_SEPARATOR, 0, PCWSTR::null());
            let edit = CreatePopupMenu().unwrap();
            add(bar, MF_POPUP, file.0 as usize, w!("&Файл"));
            add(bar, MF_POPUP, edit.0 as usize, w!("&Правка"));
            add(bar, MF_STRING, 31, w!("О программе!"));
            if by_place {
                let info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, dwStyle: MNS_NOTIFYBYPOS, ..Default::default() };
                SetMenuInfo(bar, &info).unwrap();
            }
            bar
        }
    }

    fn start(by_place: bool, deaf: bool) -> Program {
        static CLASS: Once = Once::new();
        CLASS.call_once(|| unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(program), lpszClassName: w!("OrchardTestMenus"), ..Default::default() });
        });
        let (tell, told) = channel();
        let (wake, sleep) = channel();
        let work = std::thread::spawn(move || unsafe {
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("OrchardTestMenus"), w!("Проба"), WS_OVERLAPPEDWINDOW, 0, 0, 300, 200, None, Some(classic(by_place)), None, None).unwrap();
            assert!(!IsWindowVisible(h).as_bool());
            tell.send((h.0 as isize, GetCurrentThreadId())).unwrap();
            if deaf {
                let _ = sleep.recv();
            }
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
            let _ = DestroyWindow(h);
        });
        let (window, thread) = told.recv().unwrap();
        Program { window, thread, wake, work: Some(work) }
    }

    fn bar_of(p: &Program) -> Vec<(Title, Row)> {
        titles(unsafe { GetMenu(hwnd(p.window)) }.0 as isize)
    }

    /// Waits for the last message that was posted.
    fn wait_for(p: &Program, message: u32) -> Vec<(u32, usize, isize)> {
        let start = Instant::now();
        loop {
            let all = heard(p.window);
            if all.iter().any(|h| h.0 == message) || start.elapsed() > Duration::from_secs(5) {
                return all;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn texts(rows: &[Item<Row>]) -> Vec<&str> {
        rows.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn a_classic_menu_is_read_as_it_is() {
        let p = start(false, false);
        let bar = bar_of(&p);
        let seen: Vec<(&str, bool)> = bar.iter().map(|t| (t.0.text.as_str(), t.0.opens)).collect();
        assert_eq!(seen, [("Файл", true), ("Правка", true), ("О программе!", false)]);
        let mut s = Session::new(p.window).unwrap();
        let (file, ready) = s.open(bar[0].1, LIMIT);
        assert!(ready);
        assert_eq!(texts(&file), ["Открыть…", "", "Сохранить", "Размер", "Недавние"], "one separator, and none at the ends");
        assert_eq!((file[0].hint.as_ref(), file[2].hint.as_ref()), ("Ctrl+O", "Ctrl+S"));
        assert!(file[0].command.is_some() && file[2].command.is_none() && file[3].leads && file[3].later);
        let sizes = s.open(file[3].command.unwrap(), LIMIT).0;
        assert_eq!((texts(&sizes), sizes[0].checked, sizes[1].checked), (vec!["Большой", "Малый"], true, false));
        // The window was told as if its own menu had opened, and now that everything is closed, the last one first.
        drop(s);
        let (own, file, sizes) = (unsafe { GetMenu(hwnd(p.window)) }.0 as usize, bar[0].1.sub as usize, file[3].command.unwrap().sub as usize);
        let all = wait_for(&p, WM_UNINITMENUPOPUP);
        let start = Instant::now();
        while heard(p.window).len() < 5 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(all[..3], [(WM_INITMENU, own, 0), (WM_INITMENUPOPUP, file, 0), (WM_INITMENUPOPUP, sizes, 5)]);
        assert_eq!(heard(p.window)[3..], [(WM_UNINITMENUPOPUP, sizes, 0), (WM_UNINITMENUPOPUP, file, 0)]);
    }

    #[test]
    fn a_menu_that_is_filled_late_is_there_when_it_opens() {
        let p = start(false, false);
        let bar = bar_of(&p);
        assert_eq!(rows(bar[1].1.sub, true)[0].text, "Пусто");
        let mut s = Session::new(p.window).unwrap();
        let edit = s.open(bar[1].1, LIMIT).0;
        assert_eq!(texts(&edit), ["Недавний файл"]);
        // To another title: the first one is closed and empty again before that.
        s.open(bar[0].1, LIMIT);
        assert_eq!(rows(bar[1].1.sub, true)[0].text, "Пусто");
        let again = s.open(bar[1].1, LIMIT).0[0].command.unwrap();
        s.choose(again);
        let all = wait_for(&p, WM_COMMAND);
        let last: Vec<u32> = all.iter().rev().take(2).map(|h| h.0).collect();
        assert_eq!(last, [WM_COMMAND, WM_UNINITMENUPOPUP], "as with its own menu it hears first that it is closed");
        assert_eq!(all.last().unwrap().1, LATE as usize);
        assert_eq!(all.iter().filter(|h| h.0 == WM_INITMENU).count(), 1);
        assert_eq!(all.iter().filter(|h| h.0 == WM_INITMENUPOPUP).count(), all.iter().filter(|h| h.0 == WM_UNINITMENUPOPUP).count());
    }

    #[test]
    fn what_is_chosen_is_told_as_the_program_wants_it() {
        let (number, place) = (start(false, false), start(true, false));
        for (p, message) in [(&number, WM_COMMAND), (&place, WM_MENUCOMMAND)] {
            let bar = bar_of(p);
            let mut s = Session::new(p.window).unwrap();
            let open = s.open(bar[0].1, LIMIT).0[0].command.unwrap();
            s.choose(open);
            let last = *wait_for(p, message).last().unwrap();
            assert_eq!(last, if message == WM_COMMAND { (message, 11, 0) } else { (message, 1, bar[0].1.sub) });
        }
        // A title without a menu does something by itself, and one that has changed since does nothing.
        let bar = bar_of(&number);
        Session::new(number.window).unwrap().choose(bar[2].1);
        let start = Instant::now();
        while heard(number.window).last().unwrap().1 != 31 {
            assert!(start.elapsed() < Duration::from_secs(5));
        }
        let before = heard(number.window).len();
        Session::new(number.window).unwrap().choose(Row { id: 99, ..bar[2].1 });
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(heard(number.window).len(), before);
    }

    #[test]
    fn a_program_that_never_answers_holds_nobody_up() {
        let p = start(false, true);
        let bar = bar_of(&p);
        assert_eq!(bar.len(), 3, "Windows itself knows the titles");
        let start = Instant::now();
        let mut s = Session::new(p.window).unwrap();
        let (file, ready) = s.open(bar[0].1, Duration::from_millis(80));
        assert!(!ready);
        assert!(start.elapsed() < Duration::from_millis(400), "{:?}", start.elapsed());
        assert_eq!(texts(&file)[0], "Открыть…");
        drop(s);
        assert!(start.elapsed() < Duration::from_millis(450) && heard(p.window).is_empty());
    }

    #[test]
    fn behind_a_question_the_menu_can_only_be_read() {
        let p = start(false, false);
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd(p.window), false) };
        let mut s = Session::new(p.window).unwrap();
        let bar = bar_of(&p);
        let file = s.open(bar[0].1, LIMIT).0;
        assert!(file[0].command.is_none() && file[3].leads && heard(p.window).is_empty());
        assert!(s.open(file[3].command.unwrap(), LIMIT).0.iter().all(|i| i.command.is_none()));
    }

    #[test]
    fn the_thread_answers_and_ends() {
        let p = start(false, false);
        let bar = bar_of(&p);
        let (ask, asked) = channel();
        let (send, told) = channel();
        let work = std::thread::spawn(move || {
            CAME.set(false);
            work(&asked, |t| send.send(t).is_ok());
        });
        ask.send(Ask::Open(7, p.window, bar[0].1)).unwrap();
        // Nobody wakes the thread here, so it is asked before it can fall asleep.
        drop(ask.send(Ask::Choose(p.window, bar[2].1)));
        drop(ask);
        let id = std::os::windows::io::AsRawHandle::as_raw_handle(&work);
        unsafe {
            let id = windows::Win32::System::Threading::GetThreadId(HANDLE(id));
            while PostThreadMessageW(id, WM_NULL, WPARAM(0), LPARAM(0)).is_err() && !work.is_finished() {
                std::thread::yield_now();
            }
        }
        let Ok(Told::Rows(7, row, rows)) = told.recv_timeout(Duration::from_secs(5)) else { panic!("it answers") };
        assert!(row == bar[0].1 && rows.len() == 5);
        assert_eq!(wait_for(&p, WM_COMMAND).last().unwrap().1, 31);
        work.join().unwrap();
    }

    #[test]
    fn what_comes_late_is_still_told() {
        let p = start(false, false);
        let bar = bar_of(&p);
        unsafe { SetWindowLongPtrW(hwnd(p.window), GWLP_USERDATA, LIMIT.as_millis() as isize + 200) };
        let (ask, asked) = channel();
        let (send, told) = channel();
        let work = std::thread::spawn(move || {
            CAME.set(false);
            work(&asked, |t| send.send(t).is_ok());
        });
        ask.send(Ask::Open(7, p.window, bar[1].1)).unwrap();
        let next = || match told.recv_timeout(Duration::from_secs(5)) {
            Ok(Told::Rows(7, row, rows)) if row == bar[1].1 => rows[0].text.clone(),
            _ => panic!("it answers"),
        };
        assert_eq!((next(), next()), ("Пусто".to_string(), "Недавний файл".to_string()));
        drop(ask);
        work.join().unwrap();
    }

    #[test]
    fn the_bar_waits_for_the_titles_of_the_right_window() {
        let mut h = Host::new(0, false);
        let title = Title { text: "Файл".into(), opens: true, dead: false };
        assert_eq!(h.titles_for(7), Some((vec![], false)), "the fixed ones at once");
        assert_eq!(h.titles_for(7), None);
        let row = Row { menu: 1, at: 0, id: 0, sub: 2 };
        (h.found, h.fresh) = (Found { front: 7, window: 7, titles: vec![(title.clone(), row)] }, true);
        assert_eq!(h.titles_for(7), Some((vec![title.clone()], true)), "they were late");
        // The news about the next window is here first: the bar still shows this one.
        (h.found, h.fresh) = (Found { front: 8, window: 8, titles: vec![(title.clone(), row)] }, true);
        assert_eq!((h.titles_for(7), h.used.window), (None, 7));
        assert_eq!(h.titles_for(8), Some((vec![title], false)));
    }

    /// How many of the open windows have a classic menu. It asks only Windows and none of the programs, and prints no
    /// text of a menu: `cargo test --lib -- --ignored --nocapture who_has_a_classic_menu`.
    #[test]
    #[ignore]
    fn who_has_a_classic_menu() {
        for w in apps::stacked(false) {
            let start = Instant::now();
            let found = find(hwnd(w.hwnd));
            println!("{}: {:?} titles in {:?}", apps::class_of(hwnd(w.hwnd)), found.map(|f| f.1.len()), start.elapsed());
        }
    }
}
