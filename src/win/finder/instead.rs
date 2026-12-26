//! A window of the Explorer that opens gives way to one of the finder with the same folder, whoever has opened it.
//!
//! Nothing in Windows is changed for that: a thread of its own hears of every new window and asks the Explorer, through
//! what it offers to all programs, which folder is in there. Only after the finder shows the local folder or the
//! configured starting page does the window close. The bin, network, phones, archives, searches, settings and
//! existing windows remain in Explorer.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};

use super::super::{actions, apps};
use super::service;

/// A window that has not said what is in it after this time stays: by then somebody is using it.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the hidden window is asked which files are chosen in it. Programs that show a file choose it only after the
/// folder has opened.
const HOLD: Duration = Duration::from_millis(1500);
/// While another program is still at work on it the window may not hear that it is to close: it is told again after this
/// time. One that does not close at all comes back.
const AGAIN: Duration = Duration::from_millis(400);
const STUBBORN: Duration = Duration::from_secs(4);
/// Poll only while a new Explorer window is being identified or handed over.
const TURN: u32 = 12;
const SELECTION: Duration = Duration::from_millis(70);
/// How long a folder that was wanted in the Explorer is waited for there.
const SPARED: Duration = Duration::from_secs(10);

/// What the finder does for the thread that watches.
pub trait Host: Send + 'static {
    /// A window will be wanted in a moment.
    fn warm(&self);
    /// Shows a folder, or the user's own one, and returns the window once it is on the screen.
    fn show(&self, folder: Option<PathBuf>) -> Option<isize>;
    fn choose(&self, window: isize, files: Vec<PathBuf>);
    /// The Explorer had the keyboard and is gone.
    fn front(&self, window: isize);
}

/// Folders whose next window belongs to the Explorer, since the user has asked for that.
static WANTED_THERE: Mutex<Vec<(PathBuf, Instant)>> = Mutex::new(Vec::new());

/// To be called before a folder is opened in the Explorer on purpose.
pub fn spare(folder: &Path) {
    if let Ok(mut all) = WANTED_THERE.lock() {
        all.push((folder.into(), Instant::now()));
    }
}

fn is_spared(folder: &Path) -> bool {
    let Ok(mut all) = WANTED_THERE.lock() else { return false };
    all.retain(|s| s.1.elapsed() < SPARED);
    let same = |p: &Path| p.as_os_str().eq_ignore_ascii_case(folder.as_os_str());
    all.iter().position(|s| same(&s.0)).map(|i| all.remove(i)).is_some()
}

/// Watches until it is dropped.
pub struct Watch {
    thread: u32,
    gone: Receiver<()>,
}

impl Watch {
    pub fn start(host: impl Host) -> Option<Watch> {
        Watch::begin(host, false)
    }

    /// The user's resident Finder takes new local folders even when Explorer was in front.
    pub(super) fn begin(host: impl Host, resident: bool) -> Option<Watch> {
        let (ready, started) = channel();
        let (end, gone) = channel();
        std::thread::Builder::new()
            .name("explorer".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    // The queue has to be there before anybody posts to it.
                    let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                }
                watch(&host, resident, || {
                    let _ = ready.send(unsafe { GetCurrentThreadId() });
                });
                let _ = end.send(());
            })
            .ok()?;
        Some(Watch { thread: started.recv().ok()?, gone })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        // What is hidden is still closed. An Explorer that does not answer is not waited for.
        let _ = self.gone.recv_timeout(Duration::from_millis(400));
    }
}

thread_local! {
    static HEARD: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        HEARD.with_borrow_mut(|v| v.push((event, h.0 as isize)));
    }
}

fn hwnd(id: isize) -> HWND {
    HWND(id as *mut _)
}

fn is_explorer(id: isize) -> bool {
    let mut name = [0u16; 24];
    let len = unsafe { GetClassNameW(hwnd(id), &mut name) } as usize;
    name[..len].iter().copied().eq("CabinetWClass".encode_utf16())
}

/// The windows of the Explorer that can be seen. It may keep a hidden one ready for later: that is not open yet.
fn open_already() -> HashSet<isize> {
    let mut all = HashSet::new();
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(None, last, w!("CabinetWClass"), PCWSTR::null()) } {
        if unsafe { IsWindowVisible(h) }.as_bool() {
            all.insert(h.0 as isize);
        }
        last = Some(h);
    }
    all
}

fn watch(host: &dyn Host, resident: bool, ready: impl FnOnce()) {
    let hook = |from: u32, to: u32, more: u32| unsafe { SetWinEventHook(from, to, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT | more) };
    // The finder can be in front, too, but its windows do not matter otherwise.
    let hooks = [hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0), hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW, WINEVENT_SKIPOWNPROCESS)];
    if hooks[1].is_invalid() {
        if !hooks[0].is_invalid() { let _ = unsafe { UnhookWinEvent(hooks[0]) }; }
        return;
    }
    // Asked after the hooks are there: a window in between counts as an old one, and none is missed.
    let mut left = open_already();
    // The window in front, and the one before it.
    let mut front = [unsafe { GetForegroundWindow() }.0 as isize, 0];
    let mut guests: Vec<Guest> = Vec::new();
    let mut events = Vec::new();
    ready();
    'all: loop {
        unsafe {
            if HEARD.with_borrow(Vec::is_empty) {
                if guests.is_empty() {
                    let _ = WaitMessage();
                } else {
                    let timeout = guests.iter().map(Guest::next_check).min().unwrap_or(TURN);
                    MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
            }
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    break 'all;
                }
                DispatchMessageW(&m);
            }
        }
        // COM may deliver another event. Keep the two buffers separate and reuse them.
        HEARD.with_borrow_mut(|heard| std::mem::swap(heard, &mut events));
        for (event, id) in events.drain(..) {
            match event {
                EVENT_SYSTEM_FOREGROUND if id != front[0] => front = [id, front[0]],
                // The number of a window that is gone is given to another one some day.
                EVENT_OBJECT_DESTROY => {
                    left.remove(&id);
                    if let Some(i) = guests.iter().position(|g| g.window == id) {
                        guests.swap_remove(i).gone(host);
                    }
                }
                EVENT_OBJECT_SHOW if !left.contains(&id) && !guests.iter().any(|g| g.window == id) && is_explorer(id) => {
                    // The desktop's own Finder has the Dock, menus and undo history. Exactly one process takes the window.
                    if resident && service::desktop_running() {
                        left.insert(id);
                        continue;
                    }
                    let from = if front[0] == id { front[1] } else { front[0] };
                    let computer = resident || service::running();
                    guests.push(Guest { window: id, seen: Instant::now(), inside: !computer && is_explorer(from), computer, stage: Stage::New });
                    host.warm();
                }
                _ => {}
            }
        }
        guests.retain_mut(|g| match g.step(host) {
            Next::Wait => true,
            Next::Done => {
                if unsafe { IsWindow(Some(hwnd(g.window))) }.as_bool() {
                    left.insert(g.window);
                }
                false
            }
        });
    }
    for g in &guests {
        if !matches!(g.stage, Stage::New) && is_explorer(g.window) {
            if tabs_of(hwnd(g.window)) > 1 {
                let _ = unsafe { ShowWindowAsync(hwnd(g.window), SW_SHOWNA) };
            } else {
                actions::close(&[g.window]);
            }
        }
    }
    for h in hooks {
        let _ = unsafe { UnhookWinEvent(h) };
    }
}

enum Stage {
    New,
    /// The finder has the folder on the screen. `away` once the window could not be seen any more; `files` were chosen
    /// in it when it was last asked.
    Hidden { finder: isize, since: Instant, away: bool, selection: Option<Selection> },
    /// `finder` if the keyboard has to go there from this window.
    Closing { since: Instant, told: Instant, finder: Option<isize> },
}

/// Keep only the browser we just identified, and for at most one handover.
/// Querying every Explorer window on every attempt is expensive on a busy desktop.
struct Selection {
    browser: IWebBrowser2,
    files: Vec<PathBuf>,
    checked: Option<Instant>,
}

impl Selection {
    fn ready(&mut self, since: Instant) -> bool {
        let age = since.elapsed();
        if age < HOLD && self.checked.is_some_and(|t| t.elapsed() < SELECTION) { return false; }
        let next = chosen_in(&self.browser).unwrap_or_default();
        let same = !next.is_empty() && self.files == next;
        self.files = next;
        self.checked = Some(Instant::now());
        age >= HOLD || same
    }
}

enum Next {
    Wait,
    /// It is closed, or left to the user.
    Done,
}

/// A window of the Explorer that has just opened.
struct Guest {
    window: isize,
    seen: Instant,
    /// Another window of the Explorer was in front.
    inside: bool,
    /// In service mode Home and This PC both lead to the list of disks, regardless of Explorer's LaunchTo.
    computer: bool,
    stage: Stage,
}

impl Guest {
    fn gone(&self, host: &dyn Host) {
        if let Stage::Closing { finder: Some(f), .. } = self.stage {
            host.front(f);
        }
    }

    fn next_check(&self) -> u32 {
        match self.stage {
            Stage::New | Stage::Hidden { away: false, .. } => TURN,
            Stage::Hidden { away: true, .. } => SELECTION.as_millis() as u32,
            Stage::Closing { .. } => 100,
        }
    }

    fn step(&mut self, host: &dyn Host) -> Next {
        let h = hwnd(self.window);
        if !is_explorer(self.window) {
            self.gone(host);
            return Next::Done;
        }
        // Never hide or close a second tab the user has just opened, even mid-handover.
        if tabs_of(h) > 1 {
            if !matches!(self.stage, Stage::New) { let _ = unsafe { ShowWindowAsync(h, SW_SHOWNA) }; }
            return Next::Done;
        }
        match &mut self.stage {
            Stage::New => {
                if self.seen.elapsed() >= PATIENCE { return Next::Done; }
                let Ok(Some(browser)) = browser_of(self.window) else { return Next::Wait };
                let (folder, selection) = match what_is_in(&browser, self.computer) {
                    Ok(Shows::Nothing) | Err(_) => return Next::Wait,
                    Ok(Shows::Start) => (None, None),
                    Ok(Shows::Computer) => (Some(crate::ui::finder::COMPUTER.into()), None),
                    Ok(Shows::Folder(p)) if !(is_spared(&p) | self.inside) => {
                        (Some(p), Some(Selection { browser, files: Vec::new(), checked: None }))
                    }
                    _ => return Next::Done,
                };
                if self.seen.elapsed() > PATIENCE || tabs_of(h) > 1 || !unsafe { IsWindowVisible(h) }.as_bool() {
                    return Next::Done;
                }
                let Some(finder) = host.show(folder) else { return Next::Done };
                if !is_explorer(self.window) || tabs_of(h) > 1 { return Next::Done; }
                let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
                self.stage = Stage::Hidden { finder, since: Instant::now(), away: false, selection };
            }
            Stage::Hidden { finder, since, away, selection } => {
                if unsafe { IsWindowVisible(h) }.as_bool() {
                    // A program that wants to show a file may bring it back.
                    let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
                } else if !std::mem::replace(away, true) {
                    host.front(*finder);
                }
                // Startup pages do not need a file selection. There is no reason to keep them alive.
                if let Some(s) = selection {
                    if !s.ready(*since) { return Next::Wait; }
                    if !s.files.is_empty() { host.choose(*finder, std::mem::take(&mut s.files)); }
                }
                let finder = (unsafe { GetForegroundWindow() } == h).then_some(*finder);
                actions::close(&[self.window]);
                self.stage = Stage::Closing { since: Instant::now(), told: Instant::now(), finder };
            }
            Stage::Closing { since, told, .. } => {
                if since.elapsed() > STUBBORN {
                    let _ = unsafe { ShowWindowAsync(h, SW_SHOWNA) };
                    return Next::Done;
                }
                if told.elapsed() > AGAIN {
                    actions::close(&[self.window]);
                    *told = Instant::now();
                }
            }
        }
        Next::Wait
    }
}

/// How many tabs a window has. Nobody has to answer for that.
fn tabs_of(h: HWND) -> usize {
    let (mut n, mut last) = (0, None);
    while let Ok(t) = unsafe { FindWindowExW(Some(h), last, w!("ShellTabWindowClass"), PCWSTR::null()) } {
        (n, last) = (n + 1, Some(t));
    }
    n
}

#[derive(Debug, PartialEq)]
enum Shows {
    /// It is not known yet.
    Nothing,
    Folder(PathBuf),
    /// Where the Explorer begins when it is not told a folder, as with Win and E.
    Start,
    Computer,
    /// What only the Explorer can show.
    Other,
}

fn browser_of(window: isize) -> Result<Option<IWebBrowser2>> {
    unsafe {
        // Made anew every time: one that is kept is dead after the Explorer has started again.
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        // The newest come last.
        for i in (0..all.Count()?).rev() {
            let Ok(b) = all.Item(&VARIANT::from(i)).and_then(|d| d.cast::<IWebBrowser2>()) else { continue };
            if b.HWND().is_ok_and(|h| h.0 == window) {
                return Ok(Some(b));
            }
        }
    }
    Ok(None)
}

fn view_of(b: &IWebBrowser2) -> Result<IFolderView> {
    unsafe {
        let top: IShellBrowser = b.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        top.QueryActiveShellView()?.cast()
    }
}

fn what_is_in(b: &IWebBrowser2, computer: bool) -> Result<Shows> {
    // One question for most windows; each of them may have to wait for an Explorer that is still busy with itself.
    let address = unsafe { b.LocationURL() }.map(|u| u.to_string()).unwrap_or_default();
    if let Some(p) = path_in(&address).filter(|p| is_on_disk(p)) {
        return Ok(Shows::Folder(p));
    }
    unsafe {
        let id = view_of(b)?.GetFolder::<IPersistFolder2>()?.GetCurFolder()?;
        let name = |kind| SHGetNameFromIDList(id, kind).ok().and_then(apps::taken);
        let (path, name) = (name(SIGDN_FILESYSPATH).map(PathBuf::from), name(SIGDN_DESKTOPABSOLUTEPARSING));
        CoTaskMemFree(Some(id.cast_const().cast()));
        Ok(match (path.filter(|p| is_on_disk(p)), name) {
            (Some(p), _) => Shows::Folder(p),
            (None, Some(n)) => if computer { service_page(&n) } else { starting_page(&n, begins_with_computer()) },
            (None, None) => Shows::Nothing,
        })
    }
}

/// The files that are chosen in a window.
fn chosen_in(b: &IWebBrowser2) -> Result<Vec<PathBuf>> {
    unsafe {
        // Without a choice this is an error.
        let all: IShellItemArray = view_of(b)?.Items(SVGIO_SELECTION)?;
        Ok((0..all.GetCount()?.min(200)).filter_map(|i| all.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().and_then(apps::taken)).map(PathBuf::from).collect())
    }
}

/// The path in an address of the Explorer like "file:///C:/Мои%20файлы". Not for the network, whose addresses have a name
/// in the place of the third slash.
fn path_in(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file:///")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let mut left = rest.as_bytes();
    while let [first, more @ ..] = left {
        left = more;
        let digits = |d: &[u8]| std::str::from_utf8(d).ok().and_then(|d| u8::from_str_radix(d, 16).ok());
        match (first, more.get(..2).and_then(digits)) {
            (b'%', Some(b)) => (bytes.push(b), left = &more[2..]).0,
            (b'/', _) => bytes.push(b'\\'),
            _ => bytes.push(*first),
        }
    }
    String::from_utf8(bytes).ok().filter(|p| p.as_bytes().get(1) == Some(&b':')).map(PathBuf::from)
}

/// Whether it is a folder on a disk of this computer. Those of the network stay with the Explorer, which can remove files
/// there: the finder does not, as they have no bin.
fn is_on_disk(p: &Path) -> bool {
    /// Unknown, without a disk in it, and on the network.
    const NOT_HERE: [u32; 3] = [0, 1, 4];
    let Some(root) = p.ancestors().last().filter(|r| r.as_os_str().to_string_lossy().as_bytes().get(1) == Some(&b':')) else { return false };
    !NOT_HERE.contains(&unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) }) && p.is_dir()
}

/// Whether the Explorer begins there: with its page of recent folders, or with this computer if the user has set it so.
/// Otherwise somebody wanted to see this computer, with the telephones that only the Explorer can show.
fn starting_page(name: &str, computer: bool) -> Shows {
    const RECENT: [&str; 2] = ["{F874310E-B6B7-47DC-BC84-B9E6B38F5903}", "{679F85CB-0220-4080-B29B-5540CC05AAB6}"];
    const COMPUTER: &str = "{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
    let upper = name.to_ascii_uppercase();
    if RECENT.iter().any(|id| upper.ends_with(id)) { Shows::Start }
    else if computer && upper.ends_with(COMPUTER) { Shows::Computer }
    else { Shows::Other }
}

fn service_page(name: &str) -> Shows {
    match starting_page(name, true) {
        Shows::Start => Shows::Computer,
        other => other,
    }
}

fn begins_with_computer() -> bool {
    let (mut value, mut size) = (0u32, 4u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("LaunchTo"), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    read.is_ok() && value == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn an_address_of_the_explorer_is_read() {
        let path = |a: &str| path_in(a).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(path("file:///C:/Users/А/проба%20100%25%20%231").as_deref(), Some("C:\\Users\\А\\проба 100% #1"));
        assert_eq!(path("file:///D:/%D0%9F%D0%B0%D0%BF%D0%BA%D0%B0/100%").as_deref(), Some("D:\\Папка\\100%"));
        assert_eq!([path("file://nas/фото"), path(""), path("file:///share"), path("https://a.b/c")], [None, None, None, None]);
    }

    #[test]
    fn only_folders_on_disks_go_to_the_finder() {
        let here = std::env::temp_dir();
        assert!(is_on_disk(&here));
        assert!(!is_on_disk(&std::env::current_exe().unwrap()), "an archive is a file, whatever the Explorer makes of it");
        assert!(!is_on_disk(Path::new("\\\\localhost\\нет")) && !is_on_disk(&here.join("нет такой")));
    }

    #[test]
    fn the_first_page_is_known_by_its_number() {
        let (home, computer) = ("::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}");
        assert_eq!(starting_page(home, false), Shows::Start);
        assert_eq!(starting_page(home, true), Shows::Start);
        assert_eq!(starting_page(computer, false), Shows::Other);
        assert_eq!(starting_page(computer, true), Shows::Computer);
        assert_eq!(starting_page("::{645FF040-5081-101B-9F08-00AA002F954E}", true), Shows::Other, "that is the bin");
    }

    #[test]
    fn resident_finder_opens_disks_for_both_home_pages_and_this_pc_only() {
        for page in ["::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}", "::{679f85cb-0220-4080-b29b-5540cc05aab6}", "::{20d04fe0-3aea-1069-a2d8-08002b30309d}"] {
            assert_eq!(service_page(page), Shows::Computer);
        }
        for page in ["::{645FF040-5081-101B-9F08-00AA002F954E}", "shell:NetworkPlacesFolder", "search-ms:query=abc", ""] {
            assert_eq!(service_page(page), Shows::Other);
        }
    }

    /// The real finder, whose windows are not shown. It only takes the folder of the test: should the user open a window
    /// in the meantime, that is left alone.
    struct Unseen {
        line: super::super::Line,
        dir: PathBuf,
        shown: Arc<Mutex<Vec<PathBuf>>>,
        chosen: Arc<Mutex<Vec<PathBuf>>>,
    }

    impl Host for Unseen {
        fn warm(&self) {
            self.line.warm();
        }
        fn show(&self, folder: Option<PathBuf>) -> Option<isize> {
            let folder = folder.filter(|f| *f == self.dir)?;
            self.shown.lock().unwrap().push(folder.clone());
            self.line.show(Some(folder))
        }
        fn choose(&self, window: isize, files: Vec<PathBuf>) {
            self.chosen.lock().unwrap().clone_from(&files);
            self.line.choose(window, files);
        }
        fn front(&self, window: isize) {
            self.line.front(window);
        }
    }

    /// Opens a few windows of the Explorer over a folder of its own and looks what becomes of them. The windows of the
    /// user are compared before and after. `cargo test --profile quick --lib -- --ignored --nocapture a_window_of_the_explorer`
    #[test]
    #[ignore]
    fn a_window_of_the_explorer_gives_way() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("orchard-test-{} Проба #1", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = ["а.txt", "б.txt", ".скрытый"].map(|n| dir.join(n));
        files.iter().for_each(|f| std::fs::write(f, "1").unwrap());
        let before = open_already();
        let explorer = |words: String| {
            use std::os::windows::process::CommandExt;
            // It only hands this on to the Explorer that is there already, and nobody waits for that.
            std::thread::spawn(|| std::process::Command::new("explorer.exe").raw_arg(words).status());
        };
        // What Win and E open. Nobody watches yet.
        explorer(String::new());
        let (start, mut page, mut own) = (Instant::now(), Shows::Nothing, Vec::new());
        while page == Shows::Nothing && start.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(30));
            own = open_already().difference(&before).copied().collect();
            page = own.first().and_then(|w| browser_of(*w).ok().flatten()).and_then(|b| what_is_in(&b, false).ok()).unwrap_or(Shows::Nothing);
        }
        println!("the first page: {page:?}");
        if let [own] = own.as_slice() {
            actions::close(&[*own]);
        }
        std::thread::sleep(Duration::from_millis(1000));
        let (ask, asked) = channel();
        let (ready, started) = channel();
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Ole::OleInitialize(None);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                let _ = ready.send(GetCurrentThreadId());
            }
            let mut desk = super::super::Desk::new(Arc::default());
            (desk.unseen, desk.prefs) = (true, Default::default());
            desk.run(&asked, false);
        });
        let (shown, chosen) = (Arc::<Mutex<Vec<PathBuf>>>::default(), Arc::<Mutex<Vec<PathBuf>>>::default());
        let line = super::super::Line { ask, thread: started.recv().unwrap() };
        let watch = Watch::begin(Unseen { line, dir: dir.clone(), shown: shown.clone(), chosen: chosen.clone() }, true).unwrap();
        let title = |id: isize| {
            let mut b = [0u16; 300];
            let n = unsafe { GetWindowTextW(hwnd(id), &mut b) } as usize;
            String::from_utf16_lossy(&b[..n])
        };
        // Those that show the folder of the test: the user may open others in the meantime.
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let new = || open_already().difference(&before).copied().filter(|w| title(*w).starts_with(&name)).collect::<Vec<_>>();
        // For how long a new window can be seen; `None` if it is still there in the end.
        let look = |time: u64| {
            let (start, mut first, mut last) = (Instant::now(), None, Instant::now());
            while start.elapsed() < Duration::from_millis(time) {
                match (new().is_empty(), first) {
                    (false, None) => first = Some(Instant::now()),
                    (true, Some(f)) if last.elapsed() > Duration::from_millis(700) => return Some(last - f),
                    _ => {}
                }
                if !new().is_empty() {
                    last = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            None
        };
        let mut wrong = Vec::new();
        let mut check = |what: &str, ok: bool| if !ok { wrong.push(what.to_string()) };
        check("the first page", matches!(page, Shows::Start | Shows::Computer));
        // More rounds tell more about the time, but each one flashes over the user's screen.
        for round in 0..1 {
            for (what, wants) in [("a folder", vec![]), ("a file in it", vec![files[0].clone()]), ("two files, as a browser does", files[..2].to_vec())] {
                shown.lock().unwrap().clear();
                chosen.lock().unwrap().clear();
                match wants.as_slice() {
                    [] => explorer(format!("\"{}\"", dir.display())),
                    [one] => explorer(format!("/select,\"{}\"", one.display())),
                    all => unsafe {
                        let id = |p: &Path| ILCreateFromPathW(&HSTRING::from(p.as_os_str()));
                        let (folder, items) = (id(&dir), all.iter().map(|p| id(p)).collect::<Vec<_>>());
                        let last: Vec<*const _> = items.iter().map(|i| ILFindLastID(*i).cast_const()).collect();
                        println!("  asked for them: {:?}", SHOpenFolderAndSelectItems(folder, Some(&last), 0));
                        items.iter().chain([&folder]).for_each(|i| ILFree(Some(*i)));
                    },
                }
                let seen = look(7000);
                std::thread::sleep(Duration::from_millis(HOLD.as_millis() as u64));
                println!("{round}: {what}: seen for {:?}, shown {}, chosen {}", seen, shown.lock().unwrap().len(), chosen.lock().unwrap().len());
                check(what, seen.is_some() && shown.lock().unwrap().as_slice() == [dir.clone()]);
                let (mut got, mut wants) = (chosen.lock().unwrap().clone(), wants);
                got.sort();
                wants.sort();
                check(&format!("{what}: what is chosen"), got == wants);
            }
        }
        // Left alone: a folder that was asked for in the Explorer, and an archive, which is no folder for the finder.
        shown.lock().unwrap().clear();
        spare(&dir);
        explorer(format!("\"{}\"", dir.display()));
        let seen = look(3500);
        println!("wanted in the Explorer: {} there, seen for {seen:?}", new().len());
        check("wanted in the Explorer", seen.is_none() && new().len() == 1 && shown.lock().unwrap().is_empty());
        actions::close(&new());
        std::thread::sleep(Duration::from_millis(1200));
        drop(watch);
        // Whatever went wrong, nothing of the test stays on the screen.
        let rest = new();
        actions::close(&rest);
        std::thread::sleep(Duration::from_millis(700));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(before.is_subset(&open_already()), "the windows of the user are there");
        assert!(rest.is_empty() && wrong.is_empty(), "{} left, {wrong:?}", rest.len());
    }

    #[test]
    fn a_folder_for_the_explorer_is_left_to_it_once() {
        let p = Path::new("Q:\\Проба\\Only Here");
        spare(p);
        assert!(!is_spared(Path::new("Q:\\Проба")));
        assert!(is_spared(Path::new("q:\\Проба\\only here")) && !is_spared(p));
    }
}
