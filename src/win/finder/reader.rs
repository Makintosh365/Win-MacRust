//! Reads folders and looks after them, on a thread of its own for every window: as soon as something changes in a folder
//! on view, the window hears of it.

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HSTRING};

use super::super::apps::taken;
use crate::ui::finder::entry::{Entry, Icon, Order, Stamp, found};
use crate::ui::finder::{COMPUTER, List, Place, Rows, TRASH, computer_address};
use crate::ui::sign::Sign;
use crate::ui::t;

/// What is told to the reader.
pub enum Ask {
    Watch(Vec<PathBuf>, Option<PathBuf>),
    Order(Order),
    Search(Option<(PathBuf, String)>),
    /// Disks may have come or gone.
    Places,
}

/// What it has to tell.
pub enum Tell {
    List(PathBuf, List),
    Free(PathBuf, Option<u64>),
    Places(Vec<Place>),
    Found(String, Rows),
}

/// The way to a reader. It ends when this is dropped.
pub struct Reader {
    ask: Sender<Ask>,
    bell: Arc<Bell>,
}

/// Wakes the reader up while it waits for the disks.
struct Bell(HANDLE);

// The handle of an event may be used from any thread.
unsafe impl Send for Bell {}
unsafe impl Sync for Bell {}

impl Drop for Bell {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Reader {
    pub fn start(tell: impl Fn(Tell) -> bool + Send + Clone + 'static) -> Option<Reader> {
        let (ask, asked) = channel();
        let bell = Arc::new(Bell(unsafe { CreateEventW(None, false, false, None) }.ok()?));
        let own = bell.clone();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Watcher { tell, order: Order::default(), on: Vec::new(), kinds: Kinds::default(), places: Vec::new(), hunt: Arc::default() }.run(&asked, &own);
        });
        Some(Reader { ask, bell })
    }

    pub fn ask(&self, a: Ask) {
        if self.ask.send(a).is_ok() {
            let _ = unsafe { SetEvent(self.bell.0) };
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // The channel closes with the sender; the bell makes the reader look.
        let (nobody, _) = channel();
        self.ask = nobody;
        let _ = unsafe { SetEvent(self.bell.0) };
    }
}

/// A folder on view.
struct Watched {
    path: PathBuf,
    /// Windows signals this when something has changed. Not for every disk.
    change: Option<HANDLE>,
    raw: Option<std::result::Result<Vec<Entry>, String>>,
    read: Instant,
    /// It has changed and is to be read again.
    stale: bool,
}

impl Drop for Watched {
    fn drop(&mut self) {
        if let Some(h) = self.change {
            let _ = unsafe { FindCloseChangeNotification(h) };
        }
    }
}

/// A folder that changes all the time, for example during a download, is read this often at most.
const PAUSE: Duration = Duration::from_millis(250);
/// Windows lets one wait for 64 things, one of them is the bell.
const MOST_WATCHED: usize = 60;

struct Watcher<T> {
    tell: T,
    order: Order,
    on: Vec<Watched>,
    kinds: Kinds,
    places: Vec<Place>,
    /// Counts the searches: one that is not the last any more gives up.
    hunt: Arc<AtomicU64>,
}

impl<T: Fn(Tell) -> bool + Send + Clone + 'static> Watcher<T> {
    fn run(mut self, asked: &Receiver<Ask>, bell: &Bell) {
        self.look_for_places();
        loop {
            loop {
                match asked.try_recv() {
                    Ok(Ask::Watch(paths, here)) => self.watch(paths, here),
                    Ok(Ask::Order(o)) => {
                        self.order = o;
                        for w in &self.on {
                            self.send(w);
                        }
                    }
                    Ok(Ask::Search(s)) => self.search(s),
                    Ok(Ask::Places) => self.look_for_places(),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        self.hunt.fetch_add(1, Relaxed);
                        return;
                    }
                }
            }
            let mut rest = INFINITE;
            for i in 0..self.on.len() {
                if !self.on[i].stale {
                    continue;
                }
                match PAUSE.checked_sub(self.on[i].read.elapsed()).filter(|p| !p.is_zero()) {
                    Some(p) => rest = rest.min(p.as_millis() as u32 + 1),
                    None => {
                        let new = self.read(&self.on[i].path.clone());
                        let w = &mut self.on[i];
                        (w.stale, w.read) = (false, Instant::now());
                        if w.raw.as_ref() != Some(&new) {
                            w.raw = Some(new);
                            self.send(&self.on[i]);
                        }
                    }
                }
            }
            let mut handles = vec![bell.0];
            let watched: Vec<usize> = (0..self.on.len()).filter(|i| self.on[*i].change.is_some() && !self.on[*i].stale).take(MOST_WATCHED).collect();
            handles.extend(watched.iter().filter_map(|i| self.on[*i].change));
            let woken = unsafe { WaitForMultipleObjects(&handles, false, rest) };
            let i = woken.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if let Some(w) = i.checked_sub(1).and_then(|i| watched.get(i)) {
                let w = &mut self.on[*w];
                w.stale = true;
                // Signalled once for each time it is asked again.
                if w.change.is_some_and(|h| unsafe { FindNextChangeNotification(h) }.is_err()) {
                    w.change = None;
                }
            }
        }
    }

    fn watch(&mut self, paths: Vec<PathBuf>, here: Option<PathBuf>) {
        let mut old: Vec<Watched> = std::mem::take(&mut self.on);
        for path in paths {
            if let Some(i) = old.iter().position(|w| w.path == path) {
                // The window has let go of it for a moment and wants to see it again.
                let w = old.swap_remove(i);
                self.send(&w);
                self.on.push(w);
                continue;
            }
            let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
            // First the watch and then the reading, so that nothing is missed in between.
            let change = unsafe { FindFirstChangeNotificationW(&HSTRING::from(path.as_os_str()), false, what) }.ok().filter(|h| !h.is_invalid());
            let raw = Some(self.read(&path));
            let w = Watched { path, change, raw, read: Instant::now(), stale: false };
            self.send(&w);
            self.on.push(w);
        }
        if let Some(path) = here {
            let free = free_room(&path);
            (self.tell)(Tell::Free(path, free));
        }
    }

    fn send(&self, w: &Watched) {
        let list = match &w.raw {
            Some(Ok(all)) => List::Ready(Arc::new(self.order.arrange(all.clone()).into_iter().map(Arc::new).collect())),
            Some(Err(why)) => List::Closed(why.clone()),
            None => return,
        };
        (self.tell)(Tell::List(w.path.clone(), list));
    }

    fn read(&mut self, path: &Path) -> std::result::Result<Vec<Entry>, String> {
        read_folder(path, &mut self.kinds, &self.places)
    }

    fn look_for_places(&mut self) {
        let new = find_places();
        if new != self.places {
            self.places = new.clone();
            (self.tell)(Tell::Places(new));
        }
    }

    /// Looks through a folder and everything in it, on a thread that gives up as soon as something else is looked for.
    fn search(&mut self, what: Option<(PathBuf, String)>) {
        let turn = self.hunt.fetch_add(1, Relaxed) + 1;
        let Some((root, words)) = what else { return };
        let (tell, hunt, order, places) = (self.tell.clone(), self.hunt.clone(), self.order, self.places.clone());
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            // A pause for the next letter: most words are longer than one.
            std::thread::sleep(Duration::from_millis(120));
            hunt_for(&root, &words, order, &places, &|| hunt.load(Relaxed) == turn, &|all| tell(Tell::Found(words.clone(), all)));
        });
    }
}

/// No list gets longer than this: nobody reads more, and more words help better.
const MOST_FOUND: usize = 1000;

fn hunt_for(root: &Path, words: &str, order: Order, places: &[Place], on: &dyn Fn() -> bool, tell: &dyn Fn(Rows) -> bool) {
    let mut kinds = Kinds::default();
    let mut all: Vec<Entry> = Vec::new();
    let mut sent = (0, Instant::now());
    let send = |all: &Vec<Entry>| tell(Arc::new(order.arrange(all.clone()).into_iter().map(Arc::new).collect()));
    // Folder by folder, the near ones first.
    let mut todo = std::collections::VecDeque::from([root.to_path_buf()]);
    while let Some(d) = todo.pop_front() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if !on() {
                return;
            }
            let Some(entry) = entry_of(&e, &mut kinds, places) else { continue };
            if entry.hidden && !order.hidden {
                continue;
            }
            // Links to other folders would lead round in circles. Folders of a cloud have the same mark but are none.
            let link = e.file_type().is_ok_and(|t| t.is_symlink());
            if entry.folder && !link {
                todo.push_back(entry.path.clone());
            }
            if found(&entry.label, words) {
                all.push(entry);
                if all.len() == MOST_FOUND {
                    break;
                }
            }
        }
        if all.len() >= MOST_FOUND {
            break;
        }
        if all.len() > sent.0 && sent.1.elapsed() > Duration::from_millis(200) {
            if !send(&all) {
                return;
            }
            sent = (all.len(), Instant::now());
        }
    }
    if on() {
        send(&all);
    }
}

/// One file of every kind, whose icon then stands for all of them.
pub static SAMPLES: LazyLock<Mutex<HashMap<Arc<str>, PathBuf>>> = LazyLock::new(Mutex::default);

/// What Windows calls files with a certain ending. Asked once for each.
#[derive(Default)]
struct Kinds(HashMap<String, (Arc<str>, Arc<str>)>, std::collections::HashSet<Arc<str>>);

impl Kinds {
    fn of(&mut self, ending: &str, folder: bool) -> (Arc<str>, Arc<str>) {
        let key = if folder { "/" } else { ending };
        if let Some(kind) = self.0.get(key) {
            return kind.clone();
        }
        self.0
            .entry(key.to_string())
            .or_insert_with_key(|key| {
                let file = if folder { "folder".to_string() } else if key.is_empty() { "file".into() } else { format!("a.{key}") };
                let mut info = SHFILEINFOW::default();
                let attributes = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
                let got = unsafe { SHGetFileInfoW(&HSTRING::from(file), attributes, Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
                let name = info.szTypeName;
                let kind = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)]);
                let kind = if got == 0 || kind.is_empty() { t("Документ", "Document").into() } else { kind };
                (kind.into(), key.as_str().into())
            })
            .clone()
    }
}

/// Files that have an icon of their own or a picture of what is in them.
pub fn has_own_icon(ending: &str) -> bool {
    matches!(ending, "exe" | "lnk" | "url" | "ico" | "cur" | "msi") || is_picture(ending)
}

pub fn is_picture(ending: &str) -> bool {
    matches!(
        ending,
        "png" | "jpg" | "jpeg" | "jfif" | "gif" | "bmp" | "webp" | "heic" | "heif" | "avif" | "tif" | "tiff" | "svg" | "dng" | "cr2" | "nef" | "arw" | "psd" | "mp4" | "mov" | "mkv" | "avi" | "webm" | "wmv" | "m4v" | "pdf"
    )
}

fn read_folder(path: &Path, kinds: &mut Kinds, places: &[Place]) -> std::result::Result<Vec<Entry>, String> {
    let all = std::fs::read_dir(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => t("Нет доступа к этой папке", "You do not have permission to open this folder").to_string(),
        std::io::ErrorKind::NotFound => t("Этой папки больше нет", "This folder is not there any more").to_string(),
        _ => e.to_string(),
    })?;
    Ok(all.flatten().filter_map(|e| entry_of(&e, kinds, places)).collect())
}

fn entry_of(e: &std::fs::DirEntry, kinds: &mut Kinds, places: &[Place]) -> Option<Entry> {
    // Windows gives all of this together with the name: the disk is not asked again.
    let m = e.metadata().ok()?;
    let has = |a: FILE_FLAGS_AND_ATTRIBUTES| m.file_attributes() & a.0 != 0;
    // Hidden and part of the system: not even the Explorer shows these to those who want to see hidden files.
    if has(FILE_ATTRIBUTE_HIDDEN) && has(FILE_ATTRIBUTE_SYSTEM) {
        return None;
    }
    let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
    let folder = has(FILE_ATTRIBUTE_DIRECTORY);
    let ending = if folder { String::new() } else { path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase()) };
    let (kind, key) = kinds.of(&ending, folder);
    let label = if folder && (has(FILE_ATTRIBUTE_READONLY) || has(FILE_ATTRIBUTE_SYSTEM)) {
        // Such a folder may have a translated name.
        display_name(&path).unwrap_or_else(|| name.clone())
    } else if matches!(ending.as_str(), "lnk" | "url") {
        name[..name.len() - 4].to_string()
    } else {
        name.clone()
    };
    let icon = if folder {
        Icon::Folder(places.iter().find(|p| p.path == path).map(|p| p.sign))
    } else if !super::pictures::available(m.file_attributes()) || m.is_symlink() {
        Icon::Kind(key)
    } else if has_own_icon(&ending) {
        Icon::Own(path.clone())
    } else {
        if kinds.1.insert(key.clone()) && let Ok(mut s) = SAMPLES.lock() {
            // Remember one local example per kind. Do not retain paths to every odd suffix ever seen.
            if s.len() >= 1024 && !s.contains_key(&key) {
                s.clear();
            }
            s.insert(key.clone(), path.clone());
        }
        Icon::Kind(key)
    };
    let changed = m.last_write_time();
    let hidden = has(FILE_ATTRIBUTE_HIDDEN) || name.starts_with('.');
    Some(Entry { path, name, label, folder, hidden, size: if folder { 0 } else { m.file_size() }, created: m.creation_time(), changed, stamp: stamp(changed), kind, icon })
}

/// Whether a file is only shown to those who want to see all of them: Windows says so, or it has a name with a dot in
/// front, as on the Mac.
pub fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) || std::fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0)
}

/// Where a path leads that somebody has typed.
#[derive(Debug, PartialEq)]
pub enum Way {
    Folder(PathBuf),
    File(PathBuf),
    /// Only the Explorer can go there: to the network, or to a place that is no folder.
    Elsewhere(String),
}

/// Finds out what is meant by a path as people write and paste it: in quotes, with variables like %APPDATA%, with a "~"
/// for the user's own folder, or seen from the folder `here`.
pub fn place_of(typed: &str, here: &Path) -> Option<Way> {
    let text = typed.trim().trim_matches('"').trim();
    if computer_address(text) { return Some(Way::Folder(COMPUTER.into())); }
    let mut buf = vec![0u16; 4096];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut buf)) } as usize;
    let text = if n > 1 && n <= buf.len() { String::from_utf16_lossy(&buf[..n - 1]) } else { text.to_string() }.replace('/', "\\");
    if text.starts_with("\\\\") || text.to_lowercase().starts_with("shell:") || text.starts_with("::") {
        return Some(Way::Elsewhere(text));
    }
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('\\') => home().join(rest.trim_start_matches('\\')),
        // "C:" alone would be the folder this program was in last on that disk.
        _ if text.ends_with(':') => format!("{text}\\").into(),
        _ if here.as_os_str() == COMPUTER && !Path::new(&text).is_absolute() => home().join(&text),
        _ => here.join(&text),
    };
    if text.is_empty() || !path.exists() {
        return None;
    }
    // Without the dots and with the letters as they are on the disk; a link stays what it is.
    let real = std::fs::canonicalize(&path).ok().map(|p| super::plain(&p));
    let plain = std::path::absolute(&path).unwrap_or(path);
    let path = real.filter(|r| r.to_string_lossy().to_lowercase() == plain.to_string_lossy().to_lowercase()).unwrap_or(plain);
    Some(if path.is_dir() { Way::Folder(path) } else { Way::File(path) })
}

fn display_name(path: &Path) -> Option<String> {
    let mut info = SHFILEINFOW::default();
    let got = unsafe { SHGetFileInfoW(&HSTRING::from(path.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_DISPLAYNAME) };
    let name = info.szDisplayName;
    (got != 0).then(|| String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)])).filter(|n| !n.is_empty())
}

/// A time of Windows, in steps of a ten millionth of a second, as it is on the clock here.
pub fn stamp(time: u64) -> Stamp {
    let file = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let known = time != 0 && unsafe { FileTimeToSystemTime(&file, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).is_ok() };
    if known { from_system(here) } else { Stamp::default() }
}

fn from_system(s: SYSTEMTIME) -> Stamp {
    Stamp { year: s.wYear, month: s.wMonth as u8, day: s.wDay as u8, hour: s.wHour as u8, minute: s.wMinute as u8 }
}

pub fn today() -> Stamp {
    from_system(unsafe { GetLocalTime() })
}

fn free_room(path: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free)
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().and_then(taken).map(PathBuf::from) }
}

/// The user's own folder: where a new window begins.
pub fn home() -> PathBuf {
    known_folder(&FOLDERID_Profile).unwrap_or_else(|| "C:\\".into())
}

/// Stable places only. Device probes must never delay reading a directory.
pub fn find_places() -> Vec<Place> {
    let known = [
        (FOLDERID_Desktop, t("Рабочий стол", "Desktop"), Sign::Desktop),
        (FOLDERID_Documents, t("Документы", "Documents"), Sign::Document),
        (FOLDERID_Downloads, t("Загрузки", "Downloads"), Sign::Download),
        (FOLDERID_Pictures, t("Изображения", "Pictures"), Sign::Picture),
        (FOLDERID_Music, t("Музыка", "Music"), Sign::Music),
        (FOLDERID_Videos, t("Видео", "Movies"), Sign::Film),
    ];
    let mut all: Vec<Place> = known.iter().filter_map(|(id, label, sign)| Some(Place { path: known_folder(id)?, label: label.to_string(), sign: *sign, location: false })).collect();
    let home = home();
    let name = home.file_name().map_or_else(|| home.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    all.push(Place::computer());
    all.push(Place { path: home, label: name, sign: Sign::Home, location: true });
    all.push(Place { path: TRASH.into(), label: t("Корзина", "Trash").into(), sign: Sign::Trash, location: true });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Yard(PathBuf);

    impl Yard {
        fn new(name: &str) -> Yard {
            let p = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Yard(p)
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn reader() -> (Reader, Receiver<Tell>) {
        let (send, news) = channel();
        (Reader::start(move |t| send.send(t).is_ok()).unwrap(), news)
    }

    /// The names in the next list that comes.
    fn next(news: &Receiver<Tell>) -> Vec<String> {
        loop {
            match news.recv_timeout(Duration::from_secs(5)).expect("the reader answers") {
                Tell::List(_, List::Ready(rows)) => return rows.iter().map(|e| e.label.clone()).collect(),
                Tell::List(_, List::Closed(why)) => return vec![why],
                _ => {}
            }
        }
    }

    #[test]
    fn a_change_on_the_disk_is_seen_at_once() {
        let y = Yard::new("watch");
        std::fs::write(y.0.join("глава 10.txt"), "1").unwrap();
        std::fs::write(y.0.join("глава 2.txt"), "1").unwrap();
        let (r, news) = reader();
        r.ask(Ask::Watch(vec![y.0.clone()], Some(y.0.clone())));
        assert_eq!(next(&news), ["глава 2.txt", "глава 10.txt"]);
        std::fs::create_dir(y.0.join("Альбом")).unwrap();
        assert_eq!(next(&news), ["Альбом", "глава 2.txt", "глава 10.txt"]);
        std::fs::remove_file(y.0.join("глава 10.txt")).unwrap();
        assert_eq!(next(&news), ["Альбом", "глава 2.txt"]);
        r.ask(Ask::Order(Order { back: true, ..Order::default() }));
        assert_eq!(next(&news), ["глава 2.txt", "Альбом"]);
        // The folder can be removed although it is watched.
        r.ask(Ask::Watch(vec![y.0.join("Альбом")], Some(y.0.join("Альбом"))));
        assert!(next(&news).is_empty());
        std::fs::remove_dir(y.0.join("Альбом")).unwrap();
        assert_eq!(next(&news).len(), 1, "and the window says so");
    }

    #[test]
    fn a_search_looks_into_folders_and_stops_when_asked() {
        let y = Yard::new("search");
        std::fs::create_dir_all(y.0.join("а\\б\\в")).unwrap();
        std::fs::write(y.0.join("а\\б\\в\\Отчёт за май.txt"), "1").unwrap();
        std::fs::write(y.0.join("отчет.txt"), "1").unwrap();
        std::fs::write(y.0.join("прочее.txt"), "1").unwrap();
        let round = std::process::Command::new("cmd").args(["/c", "mklink", "/j", "а\\кругом", "."]).current_dir(&y.0).output().unwrap();
        assert!(round.status.success());
        let got = Mutex::new(Vec::new());
        let look = |on: bool| hunt_for(&y.0, "отчёт", Order::default(), &[], &|| on, &|rows| {
            *got.lock().unwrap() = rows.iter().map(|e| e.label.clone()).collect();
            true
        });
        look(false);
        assert!(got.lock().unwrap().is_empty());
        look(true);
        assert_eq!(*got.lock().unwrap(), ["Отчёт за май.txt", "отчет.txt"]);
    }

    #[test]
    fn a_file_is_what_it_is() {
        let y = Yard::new("entry");
        std::fs::write(y.0.join("Заметка.TXT"), "12345").unwrap();
        std::fs::write(y.0.join("снимок.png"), "").unwrap();
        std::fs::create_dir(y.0.join("Папка")).unwrap();
        let all = Order::default().arrange(read_folder(&y.0, &mut Kinds::default(), &[]).unwrap());
        assert_eq!(all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Заметка.TXT", "Папка", "снимок.png"]);
        assert_eq!((all[0].size, &all[0].icon, all[0].folder), (5, &Icon::Kind("txt".into()), false));
        assert_eq!((&all[1].icon, all[1].folder), (&Icon::Folder(None), true));
        assert_eq!(all[2].icon, Icon::Own(y.0.join("снимок.png")));
        assert!(!all[0].kind.is_empty() && all[0].stamp.year >= 2024);
        assert!(read_folder(&y.0.join("нет такой"), &mut Kinds::default(), &[]).is_err());
    }

    #[test]
    fn a_dot_in_front_hides_a_file_as_on_the_mac() {
        let y = Yard::new("dots");
        for n in [".git", "а", ".env", "б.txt"] {
            if n.contains("git") || n == "а" { std::fs::create_dir(y.0.join(n)).unwrap() } else { std::fs::write(y.0.join(n), "1").unwrap() }
        }
        std::fs::write(y.0.join(".git\\env"), "1").unwrap();
        let names = |o: Order| o.arrange(read_folder(&y.0, &mut Kinds::default(), &[]).unwrap()).into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(Order::default()), ["а", "б.txt"]);
        assert_eq!(names(Order { hidden: true, ..Order::default() }), [".env", ".git", "а", "б.txt"]);
        assert!(is_hidden(&y.0.join(".env")) && !is_hidden(&y.0.join("б.txt")));
        // Nor does a search go into what is hidden.
        let got = Mutex::new(Vec::new());
        hunt_for(&y.0, "env", Order::default(), &[], &|| true, &|rows| {
            got.lock().unwrap().extend(rows.iter().map(|e| e.name.clone()));
            true
        });
        assert!(got.lock().unwrap().is_empty());
    }

    #[test]
    fn a_typed_path_is_understood() {
        let y = Yard::new("typed");
        std::fs::create_dir_all(y.0.join("Мои файлы")).unwrap();
        std::fs::write(y.0.join("Мои файлы\\План.txt"), "1").unwrap();
        // Without the short names that may be in the way to the folder for temporary files.
        let root = super::super::plain(&y.0.canonicalize().unwrap());
        let (folder, file) = (root.join("Мои файлы"), root.join("Мои файлы\\План.txt"));
        let go = |s: &str| place_of(s, &root);
        assert_eq!(go(&format!(" \"{}\\\" ", folder.display())), Some(Way::Folder(folder.clone())));
        assert_eq!(go("мои файлы/план.txt"), Some(Way::File(file)), "with other letters, from here");
        assert_eq!(go("Мои файлы\\..\\Мои файлы"), Some(Way::Folder(folder)));
        assert_eq!((go("~"), go("%USERPROFILE%")), (Some(Way::Folder(home())), Some(Way::Folder(home()))));
        assert_eq!(go("C:"), Some(Way::Folder("C:\\".into())));
        assert_eq!(go("Мой компьютер"), Some(Way::Folder(COMPUTER.into())));
        assert_eq!(go("shell:MyComputerFolder"), Some(Way::Folder(COMPUTER.into())));
        assert_eq!(place_of("C:", Path::new(COMPUTER)), Some(Way::Folder("C:\\".into())));
        assert_eq!((go("нет такой"), go(""), go("\\\\nas\\фото")), (None, None, Some(Way::Elsewhere("\\\\nas\\фото".into()))));
    }

    #[test]
    fn the_sidebar_has_the_disks_and_the_bin() {
        let all = super::super::places();
        assert!(all.contains(&Place::computer()));
        assert!(all.iter().any(|p| p.sign == Sign::Drive) && all.last().unwrap().path == Path::new(TRASH));
        let first = all.iter().position(|p| p.location).unwrap();
        assert!(all[first..].iter().all(|p| p.location), "the two sections do not mix");
    }
}
