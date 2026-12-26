//! Looks into the folders that are kept in the Dock, on a thread of its own: what is in them, in which order, and the
//! pictures of all that.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

use super::finder::pictures;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::text::Text;
use crate::ui::finder::Place;
use crate::ui::stack::{self, Load, Shelf, Sort, Thing};

pub enum Ask {
    /// These are in the Dock now: their icons are wanted, and new ones when something changes.
    Keep(Vec<Shelf>),
    Read(PathBuf, Sort),
    /// Pictures of these, the first one first.
    Pictures(Vec<PathBuf>),
    /// Whether downloads that are on their way are to be told of.
    Loads(bool),
}

pub enum Told {
    /// The name and the icon of something that is kept in the Dock, and whether it is a folder.
    Look(PathBuf, String, Arc<Bitmap>, bool),
    /// What is in a folder; `None` when it cannot be read.
    Inside(PathBuf, Option<Vec<Thing>>),
    Picture(PathBuf, Arc<Bitmap>),
    /// Something is on its way into a folder, or nothing is any more.
    Load(PathBuf, Option<Load>),
    /// It has arrived.
    Landed(PathBuf),
}

/// How often the folders are looked at when nobody asks. Only their own time of change is read then.
const TURN: Duration = Duration::from_millis(1500);
/// How often while something is on its way into one of them.
const LOADING: Duration = Duration::from_millis(500);
/// What has not grown for so long is not on its way any more: it was stopped, or left behind by a program that ended.
const STUCK: Duration = Duration::from_secs(4);
/// The endings that browsers and other programs give to a file until all of it is there.
const UNFINISHED: [&str; 9] = ["crdownload", "part", "partial", "download", "opdownload", "fdmdownload", "aria2", "!ut", "!qb"];
/// More than this nobody looks through in the Dock.
const MOST: usize = 500;

pub fn start(tell: impl Fn(Told) -> bool + Send + 'static) -> Sender<Ask> {
    let (ask, asked) = channel();
    std::thread::Builder::new()
        .name("shelf".into())
        .spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Looker { places: super::finder::places(), text: Text::new(), shelves: Vec::new(), icons: HashMap::new(), pictures: HashMap::new(), loads: None, tell: Box::new(tell) }.run(&asked);
        })
        .ok();
    ask
}

/// A file that is not all there yet.
struct Part {
    path: PathBuf,
    size: u64,
    seen: Instant,
    /// When there was more of it than before; not before it has been seen to grow.
    grew: Option<Instant>,
    share: Option<(u64, u64)>,
}

/// What is known about the unfinished files in one folder.
#[derive(Default)]
struct Loads {
    parts: Vec<Part>,
    /// Everything else in the folder when there was something unfinished in it last.
    names: HashSet<OsString>,
    beat: u32,
    told: Option<Load>,
}

fn is_unfinished(path: &Path) -> bool {
    path.extension().is_some_and(|e| UNFINISHED.iter().any(|u| e.eq_ignore_ascii_case(u)))
}

impl Loads {
    /// The folder has changed. Returns whether something that was on its way has become a file.
    fn read(&mut self, folder: &Path) -> bool {
        let (mut parts, mut others) = (Vec::new(), Vec::new());
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = e.path();
            if is_unfinished(&path) {
                parts.push(path);
            } else if e.metadata().is_ok_and(|m| m.len() > 0) {
                // Browsers make an empty file with the right name beforehand: that is no arrival.
                others.push(e.file_name());
            }
        }
        let was_on_its_way = self.parts.iter().any(|p| p.grew.is_some() && !parts.contains(&p.path));
        let mut known = std::mem::take(&mut self.parts);
        self.parts = parts.into_iter().map(|path| known.iter().position(|k| k.path == path).map_or_else(|| Part { size: size_of(&path), path: path.clone(), seen: Instant::now(), grew: None, share: None }, |i| known.swap_remove(i))).collect();
        let names: HashSet<OsString> = if self.parts.is_empty() && !was_on_its_way { HashSet::new() } else { others.into_iter().collect() };
        let new = was_on_its_way && names.iter().any(|n| !self.names.contains(n));
        self.names = names;
        new
    }

    /// Looks how much there is now.
    fn look(&mut self, now: Instant) -> Option<Load> {
        let mut more = false;
        for p in &mut self.parts {
            // The size in the list of a folder is only right once a file is closed: it has to be asked itself.
            let (size, share) = if p.path.extension().is_some_and(|e| e == "aria2") { control_file(&p.path) } else { (size_of(&p.path), None) };
            if size > p.size {
                p.grew = Some(now);
                more = true;
            }
            (p.size, p.share) = (size, share);
        }
        self.beat += more as u32;
        let going: Vec<&Part> = self.parts.iter().filter(|p| p.grew.is_some_and(|g| now.duration_since(g) < STUCK)).collect();
        if going.is_empty() {
            return None;
        }
        // Of several the share is only known if it is known of each.
        let sum = going.iter().try_fold((0, 0), |a, p| p.share.map(|s| (a.0 + s.0, a.1 + s.1)));
        Some(Load { share: sum.map(|s| s.0 as f32 / s.1.max(1) as f32), beat: self.beat })
    }

    fn is_going(&self) -> bool {
        // A new one is looked at again soon: only then it is known whether it grows.
        self.parts.iter().any(|p| p.grew.unwrap_or(p.seen).elapsed() < STUCK)
    }
}

fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// How much a download of aria2 has: it writes down next to the file how large that will be and which pieces are there.
/// Layout: version, 4 bytes of extensions, length and bytes of the hash, length of a piece, of all, of what was sent, and
/// the pieces as bits.
fn control_file(path: &Path) -> (u64, Option<(u64, u64)>) {
    let bytes = std::fs::read(path).unwrap_or_default();
    let read = || {
        let number = |at: usize, n: usize| Some(bytes.get(at..at + n)?.iter().fold(0u64, |a, b| a << 8 | *b as u64));
        if number(0, 2)? != 1 {
            return None;
        }
        let at = 10 + usize::try_from(number(6, 4)?).ok()?;
        let (piece, whole, bits) = (number(at, 4)?, number(at + 4, 8)?, usize::try_from(number(at + 20, 4)?).ok()?);
        let there: u64 = bytes.get(at + 24..at + 24 + bits)?.iter().map(|b| b.count_ones() as u64).sum();
        (whole > 0).then_some(((there * piece).min(whole), whole))
    };
    let share = read();
    (share.map_or(0, |s| s.0), share)
}

struct Looker {
    places: Vec<Place>,
    text: Text,
    /// What is kept, and when it had changed last as its icon was made.
    shelves: Vec<(Shelf, Option<SystemTime>)>,
    /// The icons as they were told last: one that looks the same is not told again.
    icons: HashMap<PathBuf, Arc<Bitmap>>,
    /// Unfinished files, by folder, if anybody wants to know.
    loads: Option<HashMap<PathBuf, Loads>>,
    /// Those on the piles: they are made once.
    pictures: HashMap<PathBuf, (Option<SystemTime>, Arc<Bitmap>)>,
    tell: Box<dyn Fn(Told) -> bool>,
}

impl Looker {
    fn run(mut self, asked: &Receiver<Ask>) {
        let mut wanted: Vec<PathBuf> = Vec::new();
        loop {
            // Whatever is asked now comes before pictures that were asked for earlier.
            let next = if wanted.is_empty() { asked.recv_timeout(self.pause()) } else { asked.try_recv().map_err(|_| RecvTimeoutError::Timeout) };
            let on = match next {
                Ok(Ask::Keep(all)) => {
                    let old = std::mem::take(&mut self.shelves);
                    // One that is shown as before keeps its icon.
                    let seen = |s: &Shelf| old.iter().find(|o| (&o.0.path, o.0.sort, o.0.pile) == (&s.path, s.sort, s.pile)).and_then(|o| o.1);
                    self.shelves = all.into_iter().map(|s| (seen(&s), s)).map(|(t, s)| (s, t)).collect();
                    self.look()
                }
                Ok(Ask::Read(path, sort)) => {
                    let inside = contents(&path, sort);
                    (self.tell)(Told::Inside(path, inside))
                }
                Ok(Ask::Loads(on)) => {
                    self.loads = on.then(HashMap::new);
                    self.shelves.iter_mut().for_each(|s| s.1 = None);
                    true
                }
                Ok(Ask::Pictures(all)) => {
                    wanted = all.into_iter().rev().collect();
                    true
                }
                Err(RecvTimeoutError::Timeout) => match wanted.pop() {
                    Some(p) => {
                        let picture = self.picture(&p);
                        (self.tell)(Told::Picture(p, picture))
                    }
                    None => self.look(),
                },
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if !on {
                return;
            }
        }
    }

    fn pause(&self) -> Duration {
        if self.loads.iter().flat_map(|l| l.values()).any(Loads::is_going) { LOADING } else { TURN }
    }

    /// Looks after what is on its way into a folder. `changed` when something in the folder itself has.
    fn look_at_loads(&mut self, folder: &Path, changed: bool) -> bool {
        let Some(all) = &mut self.loads else { return true };
        let l = all.entry(folder.into()).or_default();
        let landed = changed && l.read(folder);
        if l.parts.is_empty() && l.told.is_none() {
            return !landed || (self.tell)(Told::Landed(folder.into()));
        }
        let now = l.look(Instant::now());
        let new = std::mem::replace(&mut l.told, now) != now;
        (!new || (self.tell)(Told::Load(folder.into(), now))) && (!landed || (self.tell)(Told::Landed(folder.into())))
    }

    /// Makes the icons of what has changed. `false` when nobody listens any more.
    fn look(&mut self) -> bool {
        for i in 0..self.shelves.len() {
            let (shelf, seen) = self.shelves[i].clone();
            let now = std::fs::metadata(&shelf.path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            if !self.look_at_loads(&shelf.path, seen != Some(now)) {
                return false;
            }
            if seen == Some(now) {
                continue;
            }
            self.shelves[i].1 = Some(now);
            let icon = self.icon(&shelf);
            if self.icons.get(&shelf.path).is_some_and(|old| old.full().w == icon.full().w && old.full().px == icon.full().px) {
                continue;
            }
            self.icons.insert(shelf.path.clone(), icon.clone());
            let name = self.places.iter().find(|p| p.path == shelf.path).map_or_else(|| shelf.name(), |p| p.label.clone());
            let folder = shelf.path.is_dir();
            if !(self.tell)(Told::Look(shelf.path, name, icon, folder)) {
                return false;
            }
        }
        true
    }

    fn icon(&mut self, shelf: &Shelf) -> Arc<Bitmap> {
        if !shelf.path.is_dir() {
            return self.picture(&shelf.path);
        }
        let first: Vec<PathBuf> = if shelf.pile { contents(&shelf.path, shelf.sort).unwrap_or_default().into_iter().take(3).map(|t| t.path).collect() } else { Vec::new() };
        if first.is_empty() {
            return self.picture(&shelf.path);
        }
        let first: Vec<Arc<Bitmap>> = first.iter().map(|p| self.picture(p)).collect();
        Arc::new(stack::pile(&first))
    }

    fn picture(&mut self, path: &Path) -> Arc<Bitmap> {
        let meta = std::fs::symlink_metadata(path).ok();
        let time = meta.as_ref().and_then(|m| m.modified().ok());
        if let Some((_, b)) = self.pictures.get(path).filter(|p| p.0 == time) {
            return b.clone();
        }
        let folder = meta.as_ref().is_some_and(|m| m.is_dir());
        // What is only in the cloud is not fetched to be looked at.
        let here = meta.is_some_and(|m| pictures::available(m.file_attributes()) && !m.is_symlink());
        let sign = self.places.iter().find(|p| p.path == path).map(|p| p.sign);
        let b = Arc::new(pictures::portrait(path, folder.then_some(sign), here, &mut self.text));
        // Each of them takes up to a third of a megabyte.
        if self.pictures.len() > 150 {
            self.pictures.clear();
        }
        self.pictures.insert(path.into(), (time, b.clone()));
        b
    }
}

/// What is in a folder and not hidden, in this order.
fn contents(path: &Path, sort: Sort) -> Option<Vec<Thing>> {
    let mut all: Vec<(Thing, u64, u64, String)> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            if m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 || name.starts_with('.') {
                return None;
            }
            let path = e.path();
            let ending = path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
            Some((Thing { name: stack::name_of(&path), folder: m.is_dir(), path }, m.creation_time(), m.last_write_time(), ending))
        })
        .collect();
    all.sort_by_cached_key(|a| crate::ui::finder::entry::parts(&a.0.name));
    match sort {
        Sort::Name => {}
        // The newest first.
        Sort::Added => all.sort_by_key(|a| std::cmp::Reverse(a.1)),
        Sort::Changed => all.sort_by_key(|a| std::cmp::Reverse(a.2)),
        Sort::Kind => all.sort_by(|a, b| b.0.folder.cmp(&a.0.folder).then_with(|| a.3.cmp(&b.3))),
    }
    all.truncate(MOST);
    Some(all.into_iter().map(|a| a.0).collect())
}

/// The folder that a Mac has in its Dock from the start.
pub fn first() -> Vec<Shelf> {
    super::finder::downloads().map(|p| Shelf { sort: Sort::Added, ..Shelf::new(p) }).into_iter().collect()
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

    #[test]
    fn a_folder_is_read_in_the_order_that_is_asked_for() {
        let y = Yard::new("shelf-order");
        for f in ["Глава 10.txt", "Глава 2.txt", "а.png", ".скрытый"] {
            std::fs::write(y.0.join(f), f).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        std::fs::create_dir(y.0.join("Я")).unwrap();
        let names = |s: Sort| contents(&y.0, s).unwrap().into_iter().map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(names(Sort::Name), ["а.png", "Глава 2.txt", "Глава 10.txt", "Я"]);
        assert_eq!(names(Sort::Added), ["Я", "а.png", "Глава 2.txt", "Глава 10.txt"]);
        assert_eq!(names(Sort::Kind), ["Я", "а.png", "Глава 2.txt", "Глава 10.txt"]);
        assert!(contents(&y.0.join("нет"), Sort::Name).is_none());
    }

    #[test]
    fn only_what_grows_is_on_its_way() {
        let y = Yard::new("shelf-loads");
        let part = y.0.join("Фильм.mkv.crdownload");
        let write = |p: &Path, n: usize| std::fs::write(p, vec![7u8; n]).unwrap();
        // One that was left behind by a browser that has crashed.
        write(&y.0.join("старое.part"), 500);
        write(&part, 100);
        write(&y.0.join("готовое.txt"), 10);
        let (mut l, start) = (Loads::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!l.read(&y.0) && l.parts.len() == 2);
        assert_eq!(l.look(at(0)), None, "it may be an old one as well");
        write(&part, 200);
        assert_eq!(l.look(at(500)), Some(Load { share: None, beat: 1 }));
        assert_eq!(l.look(at(1000)), Some(Load { share: None, beat: 1 }), "no more has come");
        write(&part, 300);
        assert_eq!(l.look(at(1500)), Some(Load { share: None, beat: 2 }));
        assert_eq!(l.look(at(6000)), None, "it was stopped");
        // It goes on, and then it is there.
        write(&part, 400);
        assert!(l.look(at(6500)).is_some());
        std::fs::rename(&part, y.0.join("Фильм.mkv")).unwrap();
        assert!(l.read(&y.0));
        assert_eq!((l.look(at(7000)), l.read(&y.0)), (None, false));
        // One that is given up is deleted: nothing has arrived then.
        write(&part, 100);
        l.read(&y.0);
        write(&part, 200);
        l.look(at(8000));
        std::fs::remove_file(&part).unwrap();
        assert!(!l.read(&y.0));
    }

    #[test]
    fn a_share_is_only_told_where_it_is_written_down() {
        let y = Yard::new("shelf-share");
        let file = y.0.join("образ.iso.aria2");
        let control = |bits: [u8; 2]| {
            let mut b = vec![0, 1, 0, 0, 0, 0, 0, 0, 0, 20];
            b.extend([9u8; 20]);
            b.extend(1000u32.to_be_bytes());
            b.extend(15_500u64.to_be_bytes());
            b.extend(0u64.to_be_bytes());
            b.extend(2u32.to_be_bytes());
            b.extend(bits);
            std::fs::write(&file, b).unwrap();
        };
        control([0xf0, 0]);
        assert_eq!(control_file(&file), (4000, Some((4000, 15_500))));
        let (mut l, now) = (Loads::default(), Instant::now());
        l.read(&y.0);
        l.look(now);
        control([0xff, 0xff]);
        assert_eq!(l.look(now).unwrap().share, Some(1.0));
        control([0xff, 0xfe]);
        assert_eq!(l.look(now).unwrap().share, Some(15_000.0 / 15_500.0));
        // Next to one of which nothing is known, nothing is known about both.
        std::fs::write(y.0.join("а.part"), "1").unwrap();
        l.read(&y.0);
        l.look(now);
        std::fs::write(y.0.join("а.part"), "12").unwrap();
        assert_eq!(l.look(now).unwrap().share, None);
        std::fs::write(&file, "not what it should be").unwrap();
        assert_eq!(control_file(&file), (0, None));
    }

    #[test]
    fn the_icon_follows_what_is_in_the_folder() {
        let y = Yard::new("shelf-icon");
        let (send, told) = channel();
        let ask = start(move |t| send.send(t).is_ok());
        ask.send(Ask::Keep(vec![Shelf::new(y.0.clone())])).unwrap();
        let look = || match told.recv_timeout(Duration::from_secs(20)).expect("it answers") {
            Told::Look(p, name, b, folder) => {
                assert!(p == y.0 && folder);
                assert!(name.starts_with("orchard-test"));
                b
            }
            _ => panic!("nothing else was asked for"),
        };
        let empty = look();
        std::fs::write(y.0.join("а.txt"), "а").unwrap();
        let one = look();
        assert!(empty.full().px != one.full().px);
        ask.send(Ask::Read(y.0.clone(), Sort::Name)).unwrap();
        assert!(matches!(told.recv_timeout(Duration::from_secs(20)), Ok(Told::Inside(_, Some(t))) if t.len() == 1));
    }
}
