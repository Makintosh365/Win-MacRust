//! Everything that may take time happens on a thread of its own, so that no animation ever waits for it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::apps::{self, Pin, Running};
use super::displays::{self, Front};
use super::{behind, config, controls, counts, full, net, search, shelf, system, window};
use crate::gfx::bitmap::{Bitmap, app_tile};
use crate::gfx::glass::Backdrop;
use crate::ui::displays::Display;
use crate::ui::lights::Lights;
use crate::ui::net::Net;
use crate::ui::{art, control};

pub const APPS: &str = "orchard:apps";
pub const TRASH: &str = "orchard:trash";

/// The file manager has a fixed place in the Dock.
pub fn finder() -> String {
    std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase() + "\\explorer.exe"
}

#[derive(Clone)]
pub struct Look {
    pub name: String,
    pub icon: Option<Arc<Bitmap>>,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub apps: Vec<Running>,
    pub looks: Arc<HashMap<String, Look>>,
    /// The program in front; `None` when it is the desktop.
    pub front: Option<String>,
    pub front_window: isize,
    /// The display it is on, or zero for the desktop, and what lies on top on every display. With one display nobody asks.
    pub front_display: isize,
    pub fronts: Vec<Front>,
    /// What can be done with it.
    pub lights: Lights,
    /// A game or a film fills the display that is in use.
    pub fullscreen: bool,
    /// The search of Windows is open, with its field right where the Dock is.
    pub searching: bool,
    /// There is something in the bin.
    pub full_bin: bool,
    pub battery: Option<(f32, bool)>,
    pub net: Net,
    pub volume: Option<Option<u8>>,
    pub dark: bool,
}

impl Snapshot {
    fn same(&self, o: &Snapshot) -> bool {
        self.apps == o.apps
            && Arc::ptr_eq(&self.looks, &o.looks)
            && (&self.front, self.front_window, self.lights, self.dark) == (&o.front, o.front_window, o.lights, o.dark)
            && (self.fullscreen, self.searching, self.full_bin) == (o.fullscreen, o.searching, o.full_bin)
            && (self.front_display, &self.fronts) == (o.front_display, &o.fronts)
            && (self.battery, self.net, self.volume) == (o.battery, o.net, o.volume)
    }
}

pub enum News {
    Desktop(Snapshot),
    /// What Control Center shows, and the number of the last thing that was asked and is done.
    Controls(u64, control::State),
    /// The numbers on the buttons of the taskbar.
    Counts(Vec<counts::Count>),
    /// What lies behind everything on a display.
    Wallpaper(isize, Backdrop),
    Behind(behind::Seen),
    /// What Spotlight has found.
    Search(search::Found),
    /// About the folders in the Dock.
    Shelf(shelf::Told),
    Miniature(String, Arc<Bitmap>),
    /// From the File menu in Finder. Shortcut classification already happened on its worker.
    Keep(std::path::PathBuf, Option<Pin>),
}

pub enum Ask {
    /// Something happened: look now, not at the next turn.
    Look,
    /// Something went into the bin, or it was emptied.
    Bin,
    /// It is being emptied: it looks so already, until `Bin` comes.
    Emptying,
    Pins(Vec<Pin>),
    /// The displays Orchard is on.
    Screens(Vec<Display>),
    Volume(i32),
    /// Something about the network has changed.
    Network,
}

/// The ways to the threads that work for the one that draws, and the way back.
pub struct Helpers {
    pub ask: Sender<Ask>,
    pub controls: Sender<(u64, controls::Ask)>,
    pub search: Sender<search::Ask>,
    pub eye: Option<behind::Eye>,
    pub shelf: Sender<shelf::Ask>,
    pub news: Receiver<News>,
    pub post: Sender<News>,
}

/// Starts the worker, the threads behind Control Center and Spotlight, the one that reads the counters and, if `live`,
/// the one that looks behind the Dock. They post `WM_NEWS` to `tell`, the window of the Dock, when there is something to
/// receive.
pub fn start(tell: isize, live: bool) -> Helpers {
    let (ask, asked) = channel();
    let (send, news) = channel();
    let post = send.clone();
    net::watch(ask.clone());
    let other = send.clone();
    let controls = controls::start(move |done, state| send_news(&other, tell, News::Controls(done, state)));
    let other = send.clone();
    counts::start(move |all| send_news(&other, tell, News::Counts(all)));
    let other = send.clone();
    let eye = live.then(|| behind::start(tell, move |s| send_news(&other, tell, News::Behind(s)))).flatten();
    let other = send.clone();
    let search = search::start(move |found| send_news(&other, tell, News::Search(found)));
    let other = send.clone();
    let shelf = shelf::start(move |told| send_news(&other, tell, News::Shelf(told)));
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Worker { tell, send, pins: Vec::new(), screens: Vec::new(), looks: Arc::default(), looks_dark: None, trash: None, bin: None, emptying: false, papers: Vec::new(), last: None, slow: None }.run(asked);
    });
    Helpers { ask, controls, search, eye, shelf, news, post }
}

pub fn send_news(send: &Sender<News>, tell: isize, news: News) -> bool {
    let heard = send.send(news).is_ok();
    let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), window::WM_NEWS, WPARAM(0), LPARAM(0)) };
    heard
}

struct Worker {
    tell: isize,
    send: Sender<News>,
    pins: Vec<Pin>,
    screens: Vec<Display>,
    looks: Arc<HashMap<String, Look>>,
    looks_dark: Option<bool>,
    trash: Option<bool>,
    /// Whether the bin is full, and when that was found out: asking takes Windows a while.
    bin: Option<(bool, Instant)>,
    emptying: bool,
    /// What tells one wallpaper from another, for every display.
    papers: Vec<String>,
    last: Option<Snapshot>,
    /// When the things that rarely change were last looked at.
    slow: Option<Instant>,
}

/// Keep a few recent icons warm without retaining all programs opened since logon.
/// Do not write to the shared map during an ordinary poll: its identity signals a redraw.
fn trim_icons(looks: &mut Arc<HashMap<String, Look>>, files: &str, pins: &[Pin], apps: &[Running]) {
    const SPARE: usize = 32;
    if looks.len() <= pins.len() + apps.len() + 3 + SPARE {
        return;
    }
    let keep: HashSet<_> = [files, APPS, TRASH].into_iter()
        .chain(pins.iter().map(|p| p.id.as_str()))
        .chain(apps.iter().map(|a| a.id.as_str())).collect();
    Arc::make_mut(looks).retain(|id, _| keep.contains(id.as_str()));
}

impl Worker {
    fn run(mut self, asked: Receiver<Ask>) {
        let mut next = asked.recv().ok();
        loop {
            while let Some(a) = next {
                match a {
                    Ask::Look => {}
                    Ask::Bin => (self.bin, self.emptying) = (None, false),
                    Ask::Emptying => self.emptying = true,
                    Ask::Network => self.slow = None,
                    Ask::Pins(p) => self.pins = p,
                    Ask::Screens(all) => {
                        self.papers = vec![String::new(); all.len()];
                        self.screens = all;
                    }
                    Ask::Volume(n) => {
                        system::change_volume(n);
                        self.slow = None;
                    }
                }
                next = asked.try_recv().ok();
            }
            if !self.look() {
                return;
            }
            next = match asked.recv_timeout(Duration::from_millis(700)) {
                Ok(a) => Some(a),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }

    fn tell(&self, news: News) -> bool {
        send_news(&self.send, self.tell, news)
    }

    /// Looks at everything once and tells what is new. `false` when nobody listens any more.
    fn look(&mut self) -> bool {
        let mut now = self.last.clone().unwrap_or_default();
        let known: Vec<String> = now.apps.iter().map(|a| a.id.clone()).collect();
        now.apps = apps::running(&known);
        let front = unsafe { GetForegroundWindow() };
        now.front_window = front.0 as isize;
        let class = apps::class_of(front);
        let ground = unsafe { front == GetDesktopWindow() || front == GetShellWindow() };
        let desktop = front.is_invalid() || ground || matches!(class.as_str(), "Progman" | "WorkerW");
        now.front = if desktop { None } else { apps::id_of(front).or(now.front) };
        (now.front_display, now.fronts) = if self.screens.len() > 1 { displays::fronts(now.front_window, desktop, &now.apps) } else { (0, Vec::new()) };
        now.fullscreen = full::is_stage(now.front_window);
        now.lights = apps::lights_of(front, now.fullscreen);
        now.searching = class == "Windows.UI.Core.CoreWindow" && apps::is_search(front);
        now.dark = system::dark();
        let turn = self.slow.is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        if turn {
            self.slow = Some(Instant::now());
            (now.battery, now.net, now.volume) = (system::battery(), net::now(), system::volume());
        }
        self.dress(&now);
        now.looks = self.looks.clone();
        now.full_bin = self.trash == Some(true);
        if !self.last.as_ref().is_some_and(|l| l.same(&now)) {
            self.last = Some(now.clone());
            if !self.tell(News::Desktop(now)) {
                return false;
            }
        }
        if turn || self.papers.iter().any(String::is_empty) {
            for (i, (file, key)) in system::wallpaper_files(&self.screens).into_iter().enumerate() {
                let d = self.screens[i];
                if key != self.papers[i] {
                    self.papers[i] = key;
                    if !self.tell(News::Wallpaper(d.id, system::wallpaper(file.as_ref(), d.size.0 as u32, d.size.1 as u32, d.k))) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Finds the names and icons that are still missing.
    fn dress(&mut self, now: &Snapshot) {
        if self.looks_dark != Some(now.dark) {
            (self.looks, self.looks_dark, self.trash) = (Arc::default(), Some(now.dark), None);
        }
        let full = match self.bin {
            _ if self.emptying => false,
            Some((full, at)) if at.elapsed() < Duration::from_secs(8) => full,
            _ => apps::trash_is_full(),
        };
        if !self.emptying && self.bin.is_none_or(|b| b.1.elapsed() >= Duration::from_secs(8)) {
            self.bin = Some((full, Instant::now()));
        }
        let files = finder();
        trim_icons(&mut self.looks, &files, &self.pins, &now.apps);
        if self.trash != Some(full) {
            self.trash = Some(full);
            Arc::make_mut(&mut self.looks).remove(TRASH);
        }
        let wanted = [(files.as_str(), None), (APPS, None), (TRASH, None)].into_iter()
            .chain(self.pins.iter().map(|p| (p.id.as_str(), Some(p))))
            .chain(now.apps.iter().map(|a| (a.id.as_str(), None)));
        for (id, pin) in wanted {
            if !self.looks.contains_key(id) {
                let look = self.look_of(id, pin, now.dark);
                Arc::make_mut(&mut self.looks).insert(id.to_owned(), look);
            }
        }
    }

    fn look_of(&self, id: &str, pin: Option<&Pin>, dark: bool) -> Look {
        use crate::ui::t;
        let own = |name: &str| read_png(&config::folder().join("icons").join(format!("{name}.png")));
        let tile = |b: Option<Bitmap>| b.map(|b| app_tile(&b, dark));
        match id {
            APPS => Look { name: t("Приложения", "Apps").into(), icon: own("apps").or_else(|| Some(art::apps(dark))).map(Arc::new) },
            TRASH => {
                let full = self.trash == Some(true);
                let icon = own(if full { "trash-full" } else { "trash" }).unwrap_or_else(|| art::trash(full));
                Look { name: t("Корзина", "Trash").into(), icon: Some(Arc::new(icon)) }
            }
            _ if *id == finder() => Look { name: "Finder".into(), icon: Some(Arc::new(own("finder").unwrap_or_else(art::files))) },
            _ => {
                let icon = own(&apps::stem(id)).or_else(|| tile(apps::icon_of(&apps::shell_name(id))));
                let icon = icon.or_else(|| tile(pin.and_then(|p| apps::icon_of(&p.target)))).unwrap_or_else(|| art::unknown(dark));
                Look { name: pin.map(|p| p.name.clone()).unwrap_or_else(|| apps::name_of(id)), icon: Some(Arc::new(icon)) }
            }
        }
    }
}

pub fn read_png(file: &std::path::Path) -> Option<Bitmap> {
    let i = image::open(file).ok()?;
    let i = if i.width().max(i.height()) > 512 { i.resize(512, 512, image::imageops::FilterType::CatmullRom) } else { i }.to_rgba8();
    Some(Bitmap::from_rgba(i.width() as usize, i.height() as usize, i.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_polls_reuse_the_map_and_old_icons_cannot_accumulate_forever() {
        let look = |id: &str| (id.to_owned(), Look { name: id.to_owned(), icon: None });
        let mut looks = Arc::new(HashMap::from(["files", APPS, TRASH, "pinned", "open"].map(look)));
        let pins = [Pin { id: "pinned".into(), name: "Program".into(), target: "x.exe".into() }];
        let apps = [Running { id: "open".into(), windows: vec![] }];
        let original = looks.clone();
        trim_icons(&mut looks, "files", &pins, &apps);
        assert!(Arc::ptr_eq(&looks, &original));
        Arc::make_mut(&mut looks).extend((0..200).map(|i| look(&i.to_string())));
        let visible = looks.clone();
        trim_icons(&mut looks, "files", &pins, &apps);
        assert_eq!(visible.len(), 205);
        assert_eq!(looks.len(), original.len());
        assert!(original.keys().all(|id| looks.contains_key(id)));
    }
}
