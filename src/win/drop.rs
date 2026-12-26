//! Files, folders and programs that the user carries to the Dock from other windows. Where they would go is decided in
//! `ui/dock.rs`; here is what is known about them and what is done with them.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, IShellItemArray, SHCreateShellItemArrayFromDataObject, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use super::apps::{self, Pin};
use super::finder::clip::{self, Carried, Delivery};
use super::worker::{Ask, TRASH};
use super::{Desk, actions, finder, held, shelf, worker};
use crate::ui::dock::{Grip, Guest, Spot};
use crate::ui::finder::Job;
use crate::ui::stack::Shelf;
use crate::ui::t;

/// Without a word for so long and with no button down, the program they came from must have ended.
const LOST: Duration = Duration::from_secs(2);
/// Of so many the icons are fetched while they are still in the hand.
const FEW: usize = 8;

pub struct Host {
    window: isize,
    cargo: Option<Cargo>,
    /// Goes up with every cargo: an answer about an earlier one is not taken for one about this.
    number: u32,
    told: (Sender<Told>, Receiver<Told>),
    /// The icons of the Dock have changed since, which is not shown yet.
    late: bool,
}

/// What is over the Dock now.
struct Cargo {
    files: Arc<[PathBuf]>,
    /// The pointer, in pixels, and whether the files are to be copied.
    at: (i32, i32),
    copy: bool,
    heard: Instant,
    /// Nothing until a thread has looked at them.
    known: Option<Known>,
}

struct Known {
    /// The programs among them, and what is none.
    programs: Vec<Pin>,
    files: Vec<PathBuf>,
    /// There is no program among them: another one can open them all.
    plain: bool,
    /// The folders in the Dock that they can go into.
    folders: Vec<PathBuf>,
}

enum Told {
    Known(u32, Known),
    /// Work on files has come to an end.
    Done,
}

/// What letting go comes to.
#[derive(Debug, PartialEq)]
enum Deed {
    Files(Transfer),
    /// This program opens them.
    Open(String),
    /// They are kept in the Dock, after so many others.
    Programs(usize),
    Shelf(usize),
}

impl Deed {
    fn delivery(&self) -> Delivery {
        match self {
            Self::Files(Transfer::Trash) => Delivery::Trash,
            Self::Files(job) => Delivery::transfer(job.moves()),
            Self::Open(_) => Delivery::Open,
            Self::Programs(_) | Self::Shelf(_) => Delivery::Pin,
        }
    }
}

impl Host {
    pub fn new(window: HWND) -> Host {
        // Carrying wants more than the rest of COM does.
        let _ = unsafe { OleInitialize(None) };
        clip::accept_programs(window);
        Host { window: window.0 as isize, cargo: None, number: 0, told: channel(), late: false }
    }

    /// Whether new icons have to wait, because the row makes room for something.
    pub fn postpone(&mut self) -> bool {
        self.late |= self.cargo.is_some();
        self.cargo.is_some()
    }

    fn deed(&self, spot: &Spot, accepted: Option<Delivery>) -> Option<Deed> {
        let c = self.cargo.as_ref()?;
        let job = deed(spot, &c.files, c.known.as_ref()?, c.copy, accepted == Some(Delivery::Move))?;
        accepted.is_none_or(|action| job.delivery() == action).then_some(job)
    }

    fn teller(&self) -> impl Fn(Told) + Send + 'static {
        let (send, window) = (self.told.0.clone(), self.window);
        move |t| {
            let _ = send.send(t);
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        clip::refuse(HWND(self.window as *mut _));
    }
}

fn lower(p: &Path) -> PathBuf {
    p.to_string_lossy().to_lowercase().into()
}

/// Whether these can be put into a folder: a disk cannot, nor a folder into itself or into one that is in it.
pub(super) fn fit(files: &[PathBuf], folder: &Path) -> bool {
    let folder = lower(folder);
    files.iter().all(|f| can_go(f) && !folder.starts_with(lower(f)))
}

/// Whether something can leave its place at all: a disk cannot, nor what is only a name in the start menu.
fn can_go(file: &Path) -> bool {
    file.parent().is_some() && !apps::is_no_file(file)
}

/// Looks at what is carried. Shortcuts have to be read for that and the shell asked for names.
fn study(carried: &[PathBuf], shelves: &[PathBuf], finder: &str) -> Known {
    let mut k = Known { programs: Vec::new(), files: Vec::new(), plain: true, folders: Vec::new() };
    for f in carried {
        match apps::program_in(f) {
            Some(p) => {
                k.plain = false;
                // The finder has its place already.
                if p.id != finder && !k.programs.iter().any(|q| q.id == p.id) {
                    k.programs.push(p);
                }
            }
            None if apps::is_no_file(f) => k.plain = false,
            None => k.files.push(f.clone()),
        }
    }
    k.folders = shelves.iter().filter(|s| fit(carried, s) && s.is_dir()).cloned().collect();
    k
}

/// What is written over the place for them.
fn title(first: Option<String>, number: usize) -> Option<String> {
    first.map(|f| if number > 1 { format!("{}: {number}", t("Объекты", "Items")) } else { f })
}

fn key_of(path: &Path) -> String {
    Shelf::new(path.into()).key()
}

/// The effect is queried on every frame. Build the job and copy the paths only on release.
#[derive(Debug, PartialEq)]
pub(super) enum Transfer {
    Trash,
    Move(PathBuf),
    Copy(PathBuf),
}

impl Transfer {
    pub fn moves(&self) -> bool {
        !matches!(self, Self::Copy(_))
    }

    pub fn job(self, files: &[PathBuf]) -> Job {
        let files = files.to_vec();
        match self {
            Self::Trash => Job::Trash(files),
            Self::Move(into) => Job::Move { files, into },
            Self::Copy(into) => Job::Copy { files, into },
        }
    }
}

/// Between disks the default is to copy. Compare Windows disk names without allocating lowercase copies.
pub(super) fn into_folder(files: &[PathBuf], into: PathBuf, copy: bool, shift: bool) -> Transfer {
    let drive = into.components().next().map(|c| c.as_os_str()).unwrap_or_default();
    let same = |p: &PathBuf| p.components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(drive));
    if !copy && (shift || files.iter().all(same)) { Transfer::Move(into) } else { Transfer::Copy(into) }
}

fn deed(spot: &Spot, files: &[PathBuf], known: &Known, copy: bool, shift: bool) -> Option<Deed> {
    Some(match spot {
        Spot::Nowhere => return None,
        Spot::On(key) if key == TRASH => Deed::Files(Transfer::Trash),
        Spot::On(key) if Shelf::is_key(key) => {
            let into = known.folders.iter().find(|f| key_of(f) == *key)?.clone();
            Deed::Files(into_folder(files, into, copy, shift))
        }
        Spot::On(id) => Deed::Open(id.clone()),
        Spot::Among(Grip::Shelf, n) => Deed::Shelf(*n),
        Spot::Among(_, n) => Deed::Programs(*n),
    })
}

/// Puts things into a list, after `at` others. What is in there already moves and stays as it was. Returns where the
/// first of them is.
fn put<T>(all: &mut Vec<T>, new: Vec<T>, at: usize, same: impl Fn(&T, &T) -> bool) -> usize {
    let mut from = at.min(all.len());
    let mut to = from;
    for n in new {
        let n = match all.iter().position(|o| same(o, &n)) {
            Some(i) if (from..to).contains(&i) => continue,
            Some(i) => {
                let before = (i < from) as usize;
                (from, to) = (from - before, to - before);
                all.remove(i)
            }
            None => n,
        };
        all.insert(to, n);
        to += 1;
    }
    from
}

/// Paths as the words of a command line.
fn words(files: &[PathBuf]) -> String {
    let word = |f: &PathBuf| {
        let s = f.to_string_lossy();
        // The backslash at the end of a disk would take the meaning from the quote after it.
        format!("\"{s}{}\"", if s.ends_with('\\') { "\\" } else { "" })
    };
    files.iter().map(word).collect::<Vec<_>>().join(" ")
}

/// Lets a program open files. `false` when it does not take them; an ordinary one says so itself.
fn open_with(id: &str, files: &[PathBuf]) -> bool {
    unsafe {
        // The button was let go over the Dock, so its program may come to the front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if apps::is_packaged(id) {
            let open = || {
                let data = clip::data_of(files).ok_or(E_FAIL)?;
                let items: IShellItemArray = SHCreateShellItemArrayFromDataObject(&data)?;
                let manager: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
                manager.ActivateForFile(&HSTRING::from(id), &items, w!("open"))
            };
            return open().is_ok();
        }
        let folder = files.first().and_then(|f| f.parent()).map_or_else(HSTRING::new, |p| HSTRING::from(p.as_os_str()));
        ShellExecuteW(None, w!("open"), &HSTRING::from(id), &HSTRING::from(words(files)), &folder, SW_SHOWNORMAL);
        true
    }
}

/// A window nobody sees, for the questions of Windows to belong to: they come before all others then. The Dock cannot
/// be that, it would be locked for as long as one is open; and behind another window it would not be found, for there is
/// no taskbar.
fn stand() -> Option<HWND> {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_CXSCREEN) / 2, GetSystemMetrics(SM_CYSCREEN) / 2);
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("STATIC"), w!("Orchard"), WS_POPUP, x, y, 0, 0, None, None, None, None).ok()
    }
}

fn say(what: &str) {
    if cfg!(test) {
        return;
    }
    let _ = unsafe { MessageBoxW(None, &HSTRING::from(what), w!("Orchard"), MB_OK | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND) };
}

impl Desk {
    /// Takes in what is carried over the Dock and lets the row make room for it.
    pub(super) fn look_after_guests(&mut self) {
        for (window, what) in clip::take_carried() {
            if window != self.guests.window {
                self.over_spread(window, what);
                continue;
            }
            match what {
                Carried::Over { files, x, y, copy } => self.guest_over(files, (x, y), copy),
                Carried::Away => self.guest_gone(),
                Carried::Dropped { files, x, y, action } => {
                    self.guest_over(files, (x, y), action == Delivery::Copy);
                    self.guest_down(action);
                }
            }
        }
        while let Ok(news) = self.guests.told.1.try_recv() {
            match news {
                Told::Known(n, known) if n == self.guests.number => self.guest_known(known),
                Told::Known(..) => {}
                Told::Done => {
                    self.finder.iter().for_each(|f| f.read_diary());
                    self.reread_spread();
                }
            }
        }
        let Some(c) = &self.guests.cargo else { return };
        if c.heard.elapsed() > LOST && !held(VK_LBUTTON) && !held(VK_RBUTTON) {
            return self.guest_gone();
        }
        // The icons move under a pointer that rests.
        self.dock.guide(self.point(c.at.0, c.at.1));
        // Windows wants to know before it asks.
        let window = self.dock_layer.id();
        let offer = self.guests.deed(&self.dock.spot(), None);
        clip::set_delivery(window, offer.as_ref().map(Deed::delivery));
    }

    fn guest_over(&mut self, files: Arc<[PathBuf]>, at: (i32, i32), copy: bool) {
        if let Some(c) = self.guests.cargo.as_mut().filter(|c| Arc::ptr_eq(&c.files, &files)) {
            (c.at, c.copy, c.heard) = (at, copy, Instant::now());
            return;
        }
        self.guests.number += 1;
        self.close_spread();
        self.dock.welcome(Guest::default());
        let (number, tell) = (self.guests.number, self.guests.teller());
        let (carried, shelves) = (files.clone(), self.shelf.all.iter().map(|s| s.path.clone()).collect::<Vec<_>>());
        actions::aside(move || tell(Told::Known(number, study(&carried, &shelves, &worker::finder()))));
        self.guests.cargo = Some(Cargo { files, at, copy, heard: Instant::now(), known: None });
    }

    fn guest_known(&mut self, known: Known) {
        let Some(c) = &self.guests.cargo else { return };
        let mut takers: Vec<String> = known.folders.iter().map(|f| key_of(f)).collect();
        if c.files.iter().all(|f| can_go(f)) {
            takers.push(TRASH.into());
        }
        if known.plain {
            let finder = worker::finder();
            takers.extend(self.pins.iter().map(|p| &p.id).chain(self.snapshot.apps.iter().map(|a| &a.id)).filter(|id| **id != finder).cloned());
        }
        let program = title(known.programs.first().map(|p| p.name.clone()), known.programs.len());
        let file = title(known.files.first().map(|f| self.shelf.name(&Shelf::new(f.clone()))), known.files.len());
        self.dock.welcome(Guest { program, file, takers });
        if known.programs.len() + known.files.len() <= FEW {
            // Then the icon is there when it is let go.
            self.fetch_icons(known.programs.clone(), known.files.clone());
        }
        if let Some(c) = &mut self.guests.cargo {
            c.known = Some(known);
        }
    }

    /// Everything is as if nothing had been there.
    fn guest_gone(&mut self) {
        self.dock.dismiss();
        clip::set_takes(self.dock_layer.id(), None);
        if self.guests.cargo.take().is_some_and(|c| c.known.is_some()) {
            self.fetch_icons(Vec::new(), Vec::new());
        }
        if std::mem::take(&mut self.guests.late) {
            self.refresh_tiles();
        }
    }

    /// Asks for the icons of what is kept in the Dock, and of what may be soon.
    fn fetch_icons(&self, programs: Vec<Pin>, files: Vec<PathBuf>) {
        let (mut pins, mut all) = (self.pins.clone(), self.shelf.all.clone());
        pins.extend(programs.into_iter().filter(|p| !self.pins.iter().any(|q| q.id == p.id)));
        all.extend(files.into_iter().map(Shelf::new).filter(|s| !self.shelf.all.iter().any(|o| o.path == s.path)));
        let _ = self.ask.send(Ask::Pins(pins));
        let _ = self.shelf.ask.send(shelf::Ask::Keep(all));
    }

    fn guest_down(&mut self, action: Delivery) {
        let Some(c) = &self.guests.cargo else { return };
        self.dock.guide(self.point(c.at.0, c.at.1));
        let deed = self.guests.deed(&self.dock.spot(), Some(action));
        let Some(Cargo { files, known: Some(known), .. }) = self.guests.cargo.take() else { return self.guest_gone() };
        match deed {
            Some(Deed::Programs(n)) => {
                let at = put(&mut self.pins, known.programs, n, |a, b| a.id == b.id);
                self.dock.keep(&self.pins[at].id);
                self.save_pins();
            }
            Some(Deed::Shelf(n)) => {
                let new = known.files.into_iter().map(Shelf::new).collect();
                let at = put(&mut self.shelf.all, new, n, |a, b| lower(&a.path) == lower(&b.path));
                self.dock.keep(&self.shelf.all[at].key());
                self.save_shelf();
            }
            Some(Deed::Open(id)) => self.open_files(id, files.to_vec()),
            Some(Deed::Files(job)) => self.work_on(job.job(&files)),
            None => {}
        }
        // Perhaps not all that was fetched is kept.
        self.fetch_icons(Vec::new(), Vec::new());
        self.guest_gone();
    }

    /// The same two groups as for a drop from the desktop. Keeping an existing item leaves
    /// its position, name and folder options intact.
    pub(super) fn keep_item(&mut self, path: PathBuf, program: Option<Pin>) {
        let key = if let Some(pin) = program {
            let id = pin.id.clone();
            if id != worker::finder() && !self.pins.iter().any(|p| p.id == id) {
                self.pins.push(pin);
                self.save_pins();
            }
            id
        } else if let Some(old) = self.shelf.all.iter().find(|s| lower(&s.path) == lower(&path)) {
            old.key()
        } else {
            let shelf = Shelf::new(path);
            let key = shelf.key();
            self.shelf.all.push(shelf);
            self.save_shelf();
            key
        };
        self.dock.hop_once(&key);
        self.dock_dirty = true;
    }

    pub(super) fn open_files(&mut self, id: String, files: Vec<PathBuf>) {
        if self.windows_of(&id).is_empty() {
            self.dock.launch(&id);
        }
        let name = self.snapshot.looks.get(&id).map_or_else(|| apps::stem(&id), |l| l.name.clone());
        actions::aside(move || {
            if !open_with(&id, &files) {
                say(&format!("«{name}» {}", t("не открывает такие файлы.", "does not open files like this.")));
            }
        });
    }

    /// Work on files, on a thread on which Windows can ask its questions.
    pub(super) fn work_on(&self, job: Job) {
        let (tell, ask, dock) = (self.guests.teller(), self.ask.clone(), self.guests.window);
        actions::aside(move || {
            let own = stand();
            let report = finder::work(own.map_or(dock, |w| w.0 as isize), job);
            if let Some(w) = own {
                let _ = unsafe { DestroyWindow(w) };
            }
            let _ = ask.send(Ask::Bin);
            tell(Told::Done);
            if let Some(why) = report.trouble {
                say(&why);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::window::{self, Layer};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, IPersistFile};
    use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE};
    use windows::Win32::System::SystemServices::{MK_CONTROL, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::{FileOperation, IFileOperation, IShellLinkW, ShellLink};
    use windows::core::Interface;

    /// A folder of its own for one test, away from everything that belongs to the user.
    struct Yard(PathBuf);

    impl Yard {
        fn new(name: &str) -> Yard {
            let _ = unsafe { OleInitialize(None) };
            let p = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            // Windows gives long names back, not the short ones that may be in the way to the folder.
            Yard(p.canonicalize().unwrap().to_string_lossy().trim_start_matches("\\\\?\\").into())
        }
        fn file(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, name).unwrap();
            p
        }
        fn folder(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).unwrap();
            p
        }
        fn link(&self, name: &str, to: &Path) -> PathBuf {
            let p = self.0.join(name);
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(&HSTRING::from(to.as_os_str())).unwrap();
                link.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(p.as_os_str()), true).unwrap();
            }
            p
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn known(folders: &[&str]) -> Known {
        Known { programs: Vec::new(), files: Vec::new(), plain: true, folders: folders.iter().map(PathBuf::from).collect() }
    }

    #[test]
    fn programs_are_told_from_files() {
        let y = Yard::new("drop-study");
        let (game, text, docs) = (y.file("Игра.exe"), y.file("а.txt"), y.folder("Документы"));
        let (to_game, to_docs, to_text) = (y.link("Поиграть.lnk", &game), y.link("Мои.lnk", &docs), y.link("Текст.lnk", &text));
        let id = game.to_string_lossy().to_lowercase();

        assert_eq!(clip::original(&to_text), Some(text.clone()));
        assert_eq!(clip::folder_behind(&to_docs), Some(docs.clone()));
        assert_eq!(clip::folder_behind(&to_text), None);
        assert!(clip::original(&text).is_none());
        let k = study(&[to_game.clone(), text.clone()], &[docs.clone(), y.0.join("нет"), text.clone()], "finder");
        assert_eq!(k.programs, [Pin { id: id.clone(), name: "Поиграть".into(), target: to_game.to_string_lossy().into_owned() }]);
        assert_eq!((k.files, k.plain, k.folders), (vec![text.clone()], false, vec![docs.clone()]));

        let k = study(&[to_docs.clone(), to_text.clone(), docs.clone()], std::slice::from_ref(&docs), "finder");
        assert!(k.programs.is_empty() && k.plain && k.folders.is_empty(), "a folder does not go into itself");
        assert_eq!(k.files, [to_docs, to_text, docs]);

        // The same program twice is one, and the finder is not kept again.
        let k = study(&[game.clone(), to_game.clone()], &[], "finder");
        assert_eq!((k.programs.len(), k.programs[0].id.as_str(), k.programs[0].name.as_str()), (1, id.as_str(), "Игра"));
        let k = study(&[game], &[], &id);
        assert!(k.programs.is_empty() && k.files.is_empty() && !k.plain);

        // From the start menu itself comes only a name. It is kept, and goes nowhere else.
        let settings = apps::in_start_menu("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel");
        let k = study(&[settings.clone(), apps::in_start_menu("Нет такой программы")], std::slice::from_ref(&y.0), "finder");
        assert_eq!((k.programs.len(), k.programs[0].target.as_str(), k.files.len(), k.folders.len()), (1, &*settings.to_string_lossy(), 0, 0));
        assert!(!can_go(&settings) && can_go(&y.0) && !can_go(Path::new("D:\\")));
    }

    #[test]
    fn a_folder_never_goes_into_itself() {
        let go = |files: &[&str], folder: &str| fit(&files.iter().map(PathBuf::from).collect::<Vec<_>>(), Path::new(folder));
        assert!(go(&["C:\\a\\b.txt", "D:\\x"], "C:\\a"));
        assert!(!go(&["C:\\a"], "C:\\a") && !go(&["C:\\A"], "c:\\a\\b\\c") && !go(&["D:\\x", "C:\\a\\b"], "C:\\a\\B"));
        assert!(go(&["C:\\a"], "C:\\ab"), "only the names begin alike");
        assert!(!go(&["D:\\"], "C:\\a"), "a disk stays where it is");
    }

    #[test]
    fn letting_go_does_what_the_place_means() {
        let k = known(&["C:\\Папка", "D:\\Другая"]);
        let files: Vec<PathBuf> = vec!["C:\\x\\1.txt".into(), "c:\\y\\2.txt".into()];
        let does = |spot: Spot, copy: bool, shift: bool| deed(&spot, &files, &k, copy, shift);
        assert_eq!(Transfer::Trash.job(&files), Job::Trash(files.clone()));
        let on = |path: &str| Spot::On(key_of(Path::new(path)));
        let (here, there) = (PathBuf::from("C:\\Папка"), PathBuf::from("D:\\Другая"));
        assert_eq!(does(Spot::Nowhere, false, false), None);
        assert_eq!(does(Spot::On(TRASH.into()), true, false), Some(Deed::Files(Transfer::Trash)));
        assert_eq!(does(on("C:\\Папка"), false, false), Some(Deed::Files(Transfer::Move(here.clone()))));
        assert_eq!(does(on("C:\\Папка"), true, false), Some(Deed::Files(Transfer::Copy(here))));
        assert_eq!(does(on("D:\\Другая"), false, false), Some(Deed::Files(Transfer::Copy(there.clone()))));
        assert_eq!(does(on("D:\\Другая"), false, true), Some(Deed::Files(Transfer::Move(there))));
        assert_eq!(does(on("C:\\Нет"), false, false), None);
        assert_eq!(does(Spot::On("c:\\a.exe".into()), false, false), Some(Deed::Open("c:\\a.exe".into())));
        assert_eq!((does(Spot::Among(Grip::Shelf, 2), false, false), does(Spot::Among(Grip::Kept, 1), false, false)), (Some(Deed::Shelf(2)), Some(Deed::Programs(1))));
    }

    #[test]
    fn what_is_there_already_moves_and_is_not_there_twice() {
        let after = |new: &str, at: usize| {
            let mut all: Vec<char> = "abcd".chars().collect();
            let first = put(&mut all, new.chars().collect(), at, |a, b| a.eq_ignore_ascii_case(b));
            (all.into_iter().collect::<String>(), first)
        };
        let is = |s: &str, n: usize| (s.to_string(), n);
        assert_eq!([after("x", 0), after("x", 4), after("xy", 2), after("x", 99)], [is("xabcd", 0), is("abcdx", 4), is("abxycd", 2), is("abcdx", 4)]);
        // Forward, back, and to where it is.
        assert_eq!([after("A", 3), after("D", 1), after("b", 1), after("b", 2)], [is("bcad", 2), is("adbc", 1), is("abcd", 1), is("abcd", 1)]);
        assert_eq!([after("xaXd", 2), after("ab", 4)], [is("bxadc", 1), is("cdab", 2)]);
    }

    #[test]
    fn paths_stay_whole_on_a_command_line() {
        assert_eq!(words(&["C:\\Мои файлы\\а b.txt".into(), "D:\\".into()]), "\"C:\\Мои файлы\\а b.txt\" \"D:\\\\\"");
    }

    #[test]
    fn windows_hears_what_would_happen() {
        // The window is never shown, and no mouse is involved: the test calls what Windows would call.
        let y = Yard::new("drop-target");
        window::register();
        let layer = Layer::new(w!("Orchard Test")).unwrap();
        let (target, id) = (clip::target(layer.hwnd), layer.id());
        let files: Arc<[PathBuf]> = vec![y.file("а.txt"), y.folder("Папка")].into();
        let data = clip::data_of(&files).unwrap();
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        let at = POINTL { x: 40, y: 50 };
        let over = |allowed: DROPEFFECT, keys: MODIFIERKEYS_FLAGS| {
            let mut e = allowed;
            unsafe { target.DragOver(keys, at, &mut e) }.unwrap();
            e
        };
        let none = MODIFIERKEYS_FLAGS(0);
        let mut e = all;
        unsafe { target.DragEnter(&data, none, at, &mut e) }.unwrap();
        assert_eq!((e, clip::take_carried()), (DROPEFFECT_NONE, vec![(id, Carried::Over { files: files.clone(), x: 40, y: 50, copy: false })]));
        clip::set_takes(id, Some(true));
        assert_eq!((over(all, none), over(all, MK_CONTROL), over(DROPEFFECT_COPY, none)), (DROPEFFECT_MOVE, DROPEFFECT_COPY, DROPEFFECT_NONE));
        // What is only kept or opened is welcome whatever is allowed.
        clip::set_delivery(id, Some(Delivery::Pin));
        assert_eq!([all, DROPEFFECT_COPY | DROPEFFECT_MOVE, DROPEFFECT_MOVE].map(|a| over(a, none)), [DROPEFFECT_LINK, DROPEFFECT_COPY, DROPEFFECT_MOVE]);
        // Next to the pointer stands what the Dock calls it, and nothing of that once Windows has a word for it.
        assert_eq!(clip::described(&data).as_deref(), Some(t("Закрепить в Dock", "Keep in Dock")));
        clip::set_takes(id, Some(true));
        over(all, none);
        assert_eq!(clip::described(&data).as_deref(), Some(""));
        let moves = clip::take_carried();
        assert_eq!(moves.len(), 1, "positions do not accumulate between frames");
        unsafe { target.DragLeave() }.unwrap();
        assert_eq!(clip::take_carried(), [(id, Carried::Away)]);
        // The final answer of the source may be narrower than while hovering.
        // In particular a file offered for copying alone must never be trashed.
        for (offer, keys, allowed) in [
            (Delivery::Move, none, DROPEFFECT_COPY),
            (Delivery::Copy, none, DROPEFFECT_MOVE),
            (Delivery::Move, MK_CONTROL, DROPEFFECT_MOVE),
            (Delivery::Trash, MK_CONTROL, DROPEFFECT_COPY),
            (Delivery::Trash, none, DROPEFFECT_LINK),
            (Delivery::Open, none, DROPEFFECT_NONE),
            (Delivery::Pin, none, DROPEFFECT_NONE),
        ] {
            let mut effect = all;
            unsafe { target.DragEnter(&data, none, at, &mut effect) }.unwrap();
            clip::take_carried();
            clip::set_delivery(id, Some(offer));
            let mut e = allowed;
            unsafe { target.Drop(&data, keys, at, &mut e) }.unwrap();
            assert_eq!((e, clip::take_carried()), (DROPEFFECT_NONE, vec![(id, Carried::Away)]));
        }
        // The other program must not think that it has to remove them.
        for moving in [true, false] {
            let mut effect = all;
            unsafe { target.DragEnter(&data, none, at, &mut effect) }.unwrap();
            assert_eq!(effect, DROPEFFECT_NONE, "the previous drag has ended");
            clip::take_carried();
            clip::set_takes(id, Some(moving));
            let mut e = all;
            unsafe { target.Drop(&data, none, at, &mut e) }.unwrap();
            assert_eq!((e, clip::take_carried()), (DROPEFFECT_COPY, vec![(id, Carried::Dropped { files: files.clone(), x: 40, y: 50, action: Delivery::transfer(moving) })]));
        }
        unsafe { target.DragLeave() }.unwrap();
        assert_eq!(clip::take_carried(), [(id, Carried::Away)]);
        assert!(files.iter().all(|f| f.exists()));
        // The window of the Dock can really be told about it, and is let go of again.
        let host = Host::new(layer.hwnd);
        assert!(unsafe { windows::Win32::System::Ole::RegisterDragDrop(layer.hwnd, &target) }.is_err(), "it is registered");
        drop(host);
        assert!(unsafe { windows::Win32::System::Ole::RevokeDragDrop(layer.hwnd) }.is_err());
    }

    #[test]
    fn questions_have_a_window_that_nobody_sees() {
        let _ = unsafe { OleInitialize(None) };
        let own = stand().unwrap();
        unsafe {
            assert!(!IsWindowVisible(own).as_bool());
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
            work.SetOwnerWindow(own).unwrap();
            DestroyWindow(own).unwrap();
        }
    }
}
