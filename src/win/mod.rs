//! Orchard on Windows: the windows it shows and what drives them.

mod actions;
mod apps;
mod beat;
mod behind;
mod bin;
mod carry;
mod center;
mod clips;
mod config;
mod controls;
pub mod corner;
mod counts;
mod deeds;
mod desks;
mod displays;
mod drag;
mod drop;
mod finder;
mod full;
pub mod genie;
mod keys;
mod level;
mod lights;
mod list;
mod menus;
mod mini;
mod mission;
mod near;
mod net;
pub mod patience;
mod place;
mod popup;
mod prefs;
mod recent;
mod search;
mod shelf;
mod shell;
pub mod snap;
mod split;
mod spotlight;
mod spread;
mod stack;
mod stage;
mod switcher;
mod system;
mod tile;
pub mod trace;
mod warp;
mod window;
mod worker;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, CreateMutexW, GetCurrentProcess, SetPriorityClass};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::Backdrop;
use crate::gfx::text::Text;
use crate::ui::bar::{self, Bar, Part};
use crate::ui::control::{self, Act, Center};
use crate::ui::displays::Side;
use crate::ui::dock::{Dock, Grip, Kind, Panes, Tile};
use crate::ui::menu::{self, Item, Menu};
use crate::ui::motion::{Drawer, Ramp};
use crate::ui::net::Via;
use crate::ui::side::Side as DockSide;
use crate::ui::spotlight::View;
use crate::ui::stack::Shelf;
use crate::ui::t;
use crate::ui::time::Moment;
use actions::{Keys, Power};
use apps::Pin;
use popup::Popup;
use window::{Event, Input, Layer};
use worker::{APPS, Ask, News, Snapshot, TRASH};

/// What a row of a menu does.
#[derive(Clone, Debug)]
enum Command {
    Open(String),
    Keys(Keys),
    Power(Power),
    Activate(isize),
    /// A program by its id: start it or bring it to the front.
    Tile(String),
    Pin(String),
    Unpin(String),
    ShowInFolder(String),
    Hide(String),
    HideOthers,
    ShowAll,
    Close(String),
    Minimize,
    Zoom,
    /// Target the window that owned this menu, even if a different one takes focus mid-animation.
    Split(isize, Option<crate::ui::split::Side>),
    EmptyTrash,
    /// Something about a folder or a file next to the bin.
    Shelf(std::path::PathBuf, stack::Do),
    /// Opens what is in such a folder.
    Thing(std::path::PathBuf),
    Autostart(bool),
    /// Something for Orchard's own finder.
    Finder(crate::ui::finder::Command),
    /// Something about a program in the Dock.
    Program(tile::Do),
    /// Something about where the Dock stands and how it looks.
    Dock(place::Set),
    /// The window with the settings of the menu bar.
    BarSettings,
    CloseBarSettings,
    StageManager,
    /// A row of a menu that belongs to the program in front.
    Own(menus::Row),
    Quit,
}

/// How far the glass of the Dock blurs what is behind it, in points.
const BLUR: f32 = 11.0;
/// The number of the key for Mission Control; Spotlight has the first.
const MISSION_KEY: i32 = 2;
/// Those that lead to the desktop on the left and on the right.
const WALK_KEYS: [i32; 2] = [3, 4];

struct OpenCenter {
    center: Center,
    layer: Layer,
    /// Where its display begins, and the pixels to a point there.
    origin: (i32, i32),
    k: f32,
    panes: control::Panes,
    canvas: Canvas,
}

impl OpenCenter {
    /// Moves it on and shows it, if anything changed.
    fn step(&mut self, dt: f32, text: &mut Text) {
        if self.center.step(dt) {
            let (win, k) = (self.center.window(), self.k);
            // It is larger while the tiles are arranged.
            let size = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            if (self.canvas.w, self.canvas.h) != size {
                self.canvas = Canvas::new(size.0, size.1);
            }
            self.center.paint(&mut self.canvas, text, &self.panes, k);
            self.layer.show(&self.canvas, (win.x * k).round() as i32 + self.origin.0, (win.y * k).round() as i32 + self.origin.1);
        }
    }
}

struct Desk {
    /// The display that is being worked on, see `displays`: where it begins, its size and its pixels to a point.
    origin: (i32, i32),
    screen: (i32, i32),
    k: f32,
    displays: displays::Host,
    text: Text,
    dock: Dock,
    bar: Bar,
    /// The glass of the Dock now, and the one it has in front of the wallpaper alone.
    panes: Panes,
    wall: Panes,
    /// The thread that looks behind the Dock, what it was told last, and whether it has shown something other than the
    /// wallpaper.
    eye: Option<behind::Eye>,
    place: Option<behind::Place>,
    live: bool,
    /// The wallpaper of the display that is being worked on.
    backdrop: Backdrop,
    /// What is carried over the Dock from other windows. It goes before the window of the Dock does.
    guests: drop::Host,
    dock_layer: Layer,
    bar_layer: Layer,
    dock_canvas: Canvas,
    bar_canvas: Canvas,
    /// Both leave the screen to games, films and the search of Windows.
    dock_drawer: Drawer,
    bar_drawer: Drawer,
    lights: lights::Host,
    /// What brings them back over a film or a page in full screen: the Dock, and the bar in hand.
    full: full::Host,
    over: full::Over,
    /// How much the bar in hand is there: one that is not in use is pale.
    awake: Ramp,
    /// Nothing while the Dock hides, as with the bar.
    dock_edge: Option<shell::Edge>,
    /// The Dock on its way to another edge.
    walk: place::Walk,
    /// Nothing while the bar hides over the desktop: windows get that room too.
    bar_edge: Option<shell::Edge>,
    /// Goes with the desk, before the taskbar is brought back.
    watch: Option<shell::Watch>,
    menu: Option<Popup<Command>>,
    /// Menus that are fading away.
    leaving: Vec<Popup<Command>>,
    /// What is done once they are gone: a window that closes comes to the front of everything for a moment.
    after: Option<Command>,
    center: Option<OpenCenter>,
    mission: Option<mission::Overview>,
    overviews: mission::Host,
    /// The way to the next desktop, without the overview.
    beside: Option<mission::Walk>,
    /// Control Center while it fades away.
    fading: Option<OpenCenter>,
    /// What it shows, the way to change that, and how often something was asked for.
    controls: control::State,
    ask_controls: Sender<(u64, controls::Ask)>,
    asked: u64,
    /// How its tiles are arranged, and the gallery for that.
    editor: center::Host,
    /// The sign for the keys of the volume.
    level: level::Host,
    spotlight: spotlight::Host,
    /// Timers, notes in the corner and what was copied.
    deeds: deeds::Host,
    prefs: prefs::Host,
    /// The question before the bin is emptied.
    bin: bin::Host,
    stage: stage::Host,
    menus: menus::Host,
    switcher: switcher::Host,
    /// `None` when another program has it.
    _mission_key: Option<keys::HotKey>,
    _walk_keys: [Option<keys::HotKey>; 2],
    pressed: Option<String>,
    hand: drag::Hand,
    /// The icon whose menu is open stays dark until the menu is gone.
    marked: Option<String>,
    snapshot: Snapshot,
    counts: Vec<counts::Count>,
    pins: Vec<Pin>,
    /// The folders and files next to the bin, and what is open over one of them.
    shelf: stack::Host,
    spread: Option<spread::Open>,
    /// What is known about the programs for their menus.
    tiles: tile::Host,
    ask: Sender<Ask>,
    news: Receiver<News>,
    post: Sender<News>,
    minis: mini::Host,
    settings: config::Settings,
    /// Orchard's own finder, if the user wants it instead of the Explorer.
    finder: Option<finder::Link>,
    dock_dirty: bool,
    bar_dirty: bool,
    /// The icons in the Dock are not yet those that there should be.
    tiles_late: bool,
    buttons: (bool, bool),
    beat: beat::Beat,
    /// Lets windows fly into the Dock and back.
    genie: Option<genie::Genie>,
    /// When the window in front was photographed last because a menu is open.
    photo: Option<Instant>,
    /// Gives windows their places at the edges of the displays.
    _snap: Option<snap::Snap>,
    _corners: Option<corner::Corners>,
    /// Two windows side by side over all of a display. They go back to their places when it goes.
    _split: Option<split::Splits>,
    quit: bool,
}

thread_local! {
    static POKE: std::cell::OnceCell<Sender<Ask>> = const { std::cell::OnceCell::new() };
}

/// Another window came to the front or was minimized: the worker should look at once.
unsafe extern "system" fn something_moved(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    // Windows may still call this while the thread is ending.
    let _ = POKE.try_with(|p| p.get().map(|s| s.send(Ask::Look)));
}

fn cursor() -> (i32, i32) {
    // Where that of the user is while the tests of the whole desk run is not what they are about either.
    #[cfg(test)]
    if let Some(p) = displays::tests::POINTER.get() {
        return p;
    }
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

thread_local! {
    /// A button of the mouse went down since `tapped` was asked last.
    static TAPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn held(key: VIRTUAL_KEY) -> bool {
    // What the user does with the mouse while the tests run is nothing that they should see.
    if cfg!(test) {
        return false;
    }
    let now = unsafe { GetAsyncKeyState(physical(key).0 as i32) };
    // The lowest bit tells of a key that went down since the last call, even if it is up again.
    if now & 1 != 0 && [VK_LBUTTON, VK_RBUTTON].contains(&key) {
        TAPPED.set(true);
    }
    now < 0
}

/// Windows says of the buttons themselves whether they are down, but messages tell what they mean to those who have swapped
/// them: the key to ask for.
fn physical(key: VIRTUAL_KEY) -> VIRTUAL_KEY {
    if [VK_LBUTTON, VK_RBUTTON].contains(&key) && unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { swapped(key) } else { key }
}

fn swapped(key: VIRTUAL_KEY) -> VIRTUAL_KEY {
    match key {
        VK_LBUTTON => VK_RBUTTON,
        VK_RBUTTON => VK_LBUTTON,
        other => other,
    }
}

/// Whether a button went down since this was asked last, as far as `held` was asked for it: a tap on a touchpad is over
/// before the next frame looks.
fn tapped() -> bool {
    TAPPED.take()
}

fn set_language(russian: Option<bool>) {
    crate::ui::set_russian(russian.unwrap_or_else(|| unsafe { GetUserDefaultUILanguage() } & 0x3ff == 0x19));
}

fn startup_error(message: &str) {
    let text = windows::core::HSTRING::from(message);
    unsafe {
        MessageBoxW(None, &text, w!("Orchard"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
    }
}

pub fn run() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let number = |i: usize| args.get(i).and_then(|a| a.to_str()?.parse::<u32>().ok()).unwrap_or(0);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    match args.first().and_then(|a| a.to_str()) {
        Some("--guard") => return shell::guard(number(1), shell::Before::from_number(number(2)), args.get(3).map(std::path::Path::new)),
        Some("--finder") => {
            set_language(config::finder_language());
            return finder::alone(args.get(1).map(Into::into));
        }
        Some(mode @ ("--finder-service" | "--finder-enable" | "--finder-stop" | "--finder-disable")) => {
            set_language(config::finder_language());
            if let Err(message) = finder::service::command(mode) {
                startup_error(&message);
                std::process::exit(1);
            }
            return;
        }
        Some(mode) if mode.starts_with("--finder-") => {
            set_language(config::finder_language());
            startup_error(t("Неизвестный параметр запуска Finder.", "Unknown Finder startup option."));
            std::process::exit(2);
        }
        Some("--restore") => {
            if !shell::manual_restore() {
                set_language(config::finder_language());
                startup_error(t(
                    r"Не удалось восстановить панель задач. Закройте Orchard, дождитесь запуска Проводника и проверьте доступ к %APPDATA%\Orchard\taskbar.txt.",
                    r"Could not restore the taskbar. Quit Orchard, wait for Explorer to start and check access to %APPDATA%\Orchard\taskbar.txt.",
                ));
            }
            return;
        }
        _ => {}
    }
    // As Windows does for its own shell: while programs are built or videos made the Dock has to answer all the same.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) };
    let settings = config::settings();
    set_language(settings.as_ref().and_then(|s| s.russian));
    // Only one Orchard: starting it again offers to end the first one.
    let Ok(only) = (unsafe { CreateMutexW(None, true, shell::ONLY) }) else {
        return startup_error(t("Не удалось проверить, запущен ли уже Orchard. Попробуйте ещё раз.", "Could not check if Orchard is already running. Please try again."));
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && !shell::comes_free(only) {
        unsafe {
            let question = windows::core::HSTRING::from(t("Orchard уже работает. Завершить его?", "Orchard is already running. Quit it?"));
            let answer = MessageBoxW(None, &question, w!("Orchard"), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND);
            if let (IDYES, Ok(first)) = (answer, FindWindowW(window::CLASS, w!("Orchard Dock"))) {
                let _ = PostMessageW(Some(first), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        return;
    }
    let Some(mut settings) = settings else {
        return startup_error(t(
            r"Не удалось открыть %APPDATA%\Orchard\settings.txt. Проверьте доступ к файлу и повторите запуск. Настройки Windows остались прежними.",
            r"Could not open %APPDATA%\Orchard\settings.txt. Check file access and try again. Windows settings have been left unchanged.",
        ));
    };
    // The guard of an Orchard that has just been ended may be putting everything back at this moment.
    let Some(turn) = shell::Turn::take() else {
        return startup_error(t("Восстановление рабочего стола ещё не завершено. Повторите запуск позже.", "Desktop recovery is still busy. Please try again later."));
    };
    let Ok(previous) = shell::previous() else {
        drop(turn);
        return startup_error(t(
            r"Не удалось прочитать %APPDATA%\Orchard\taskbar.txt. Проверьте файл восстановления и повторите запуск. Настройки Windows остались прежними.",
            r"Could not read %APPDATA%\Orchard\taskbar.txt. Check the recovery file and try again. Windows settings have been left unchanged.",
        ));
    };
    let saved = previous.unwrap_or_default();
    split::restore_left();
    let before = shell::Before {
        taskbar: settings.hide_taskbar.then(|| saved.taskbar.unwrap_or_else(shell::taskbar_state)),
        docking: settings.tiling.then(|| saved.docking.unwrap_or_else(shell::docking)),
    };
    let guarded = shell::prepare(previous, before, settings.split_view);
    if !guarded {
        (settings.hide_taskbar, settings.tiling, settings.split_view) = (false, false, false);
    } else {
        if settings.hide_taskbar {
            shell::hide_taskbar();
        }
        if settings.tiling {
            shell::set_docking(false);
        }
    }
    drop(turn);
    window::register();
    if let Ok(desk) = Desk::new(settings.clone()) {
        desk.run();
    }
    shell::finish_errands();
    if guarded {
        shell::restore(before);
    }
}

impl Desk {
    fn new(settings: config::Settings) -> windows::core::Result<Desk> {
        Desk::with(settings, worker::start)
    }

    /// `start` starts the threads that work for this one.
    fn with(settings: config::Settings, start: impl FnOnce(isize, bool) -> worker::Helpers) -> windows::core::Result<Desk> {
        let all = displays::list(settings.all_displays);
        let (main, points) = (all[0], all[0].points());
        let (dock_layer, bar_layer) = (Layer::new(w!("Orchard Dock"))?, Layer::new(w!("Orchard Menu Bar"))?);
        let worker::Helpers { ask, controls: ask_controls, search: ask_search, eye, shelf, news, post } = start(dock_layer.id(), settings.live_glass);
        let mut pins = config::pins(|| {
            let finder = worker::finder();
            apps::taskbar_pins().into_iter().filter(|p| p.id != finder).collect()
        });
        apps::renew(&mut pins);
        let mut text = Text::new();
        let fonts = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
        for f in ["segoeui.ttf", "msyh.ttc", "YuGothM.ttc", "malgun.ttf", "seguisym.ttf"] {
            if let Ok(data) = std::fs::read(fonts.join(f)) {
                text.add_fallback(data);
            }
        }
        let mut bar = Bar::new(points.0);
        bar.logo = worker::read_png(&config::folder().join("logo.png")).map(std::sync::Arc::new);
        let backdrop = displays::no_wallpaper();
        let wall = Panes::new(&backdrop, false);
        let genie = settings.minimize.and_then(|m| genie::Genie::start(m, vec![dock_layer.id(), bar_layer.id()]));
        let genie_hand = genie.as_ref().map(genie::Genie::hand);
        let prefs = prefs::Host::new();
        let finder = if settings.finder { finder::Link::start(genie_hand.clone(), post.clone(), dock_layer.id(), prefs.pen.finder()) } else { None };
        let _corners = if settings.window_buttons == config::Buttons::Window { corner::Corners::start(genie.as_ref().map(genie::Genie::hand), None) } else { None };
        let dock_id = dock_layer.id();
        let mut desk = Desk {
            origin: main.origin,
            screen: main.size,
            k: main.k,
            displays: displays::Host::new(&all),
            dock: Dock::new(settings.size, settings.zoom, points),
            bar,
            panes: wall.clone(),
            wall,
            eye,
            place: None,
            live: false,
            backdrop,
            genie,
            photo: None,
            _snap: if settings.tiling { snap::Snap::start(genie_hand.clone()) } else { None },
            _corners,
            _split: if settings.split_view { split::Splits::start(dock_layer.id(), genie_hand.clone()) } else { None },
            dock_edge: None,
            walk: place::Walk::default(),
            bar_edge: None,
            watch: if settings.hide_taskbar { shell::Watch::new() } else { None },
            spotlight: spotlight::Host::new(ask_search, dock_layer.hwnd, settings.spotlight_key),
            _walk_keys: [0, 1].map(|i| settings.desktop_keys[i].and_then(|k| keys::HotKey::new(dock_layer.hwnd, WALK_KEYS[i], k))),
            _mission_key: settings.mission_key.and_then(|k| keys::HotKey::new(dock_layer.hwnd, MISSION_KEY, k)),
            deeds: deeds::Host::new(settings.clipboard_history),
            prefs,
            editor: center::Host::new(),
            level: level::Host::new(dock_layer.hwnd, &settings),
            bin: bin::Host::new(),
            stage: stage::Host::new(settings.stage_manager, (0, 0)),
            menus: menus::Host::new(dock_layer.id(), settings.app_menus),
            switcher: switcher::Host::new(dock_layer.hwnd, settings.app_switcher),
            full: full::Host::new(dock_layer.id()),
            over: full::Over::default(),
            awake: Ramp::at(1.0),
            guests: drop::Host::new(dock_layer.hwnd),
            dock_layer,
            bar_layer,
            dock_canvas: Canvas::new(1, 1),
            bar_canvas: Canvas::new(1, 1),
            dock_drawer: place::drawer(),
            bar_drawer: displays::drawer(),
            lights: lights::Host::default(),
            menu: None,
            leaving: Vec::new(),
            after: None,
            center: None,
            mission: None,
            overviews: mission::Host::default(),
            beside: None,
            fading: None,
            controls: control::State::default(),
            ask_controls,
            asked: 0,
            pressed: None,
            hand: drag::Hand::new(),
            marked: None,
            counts: Vec::new(),
            snapshot: Snapshot::default(),
            shelf: stack::Host::new(shelf),
            spread: None,
            tiles: tile::Host::new(dock_id),
            pins,
            ask,
            news,
            post,
            minis: mini::Host::default(),
            finder,
            settings,
            dock_dirty: false,
            bar_dirty: false,
            tiles_late: true,
            buttons: (false, false),
            beat: beat::Beat::new(),
            quit: false,
            text,
        };
        POKE.with(|p| p.set(desk.ask.clone()).ok());
        unsafe {
            // A window that was carried to another display takes the menu bar along.
            for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND)] {
                SetWinEventHook(a, b, None, Some(something_moved), 0, 0, WINEVENT_OUTOFCONTEXT);
            }
        }
        let _ = desk.ask.send(Ask::Pins(desk.pins.clone()));
        desk.follow_dock_settings();
        let _ = desk.shelf.ask.send(shelf::Ask::Loads(desk.settings.downloads_progress));
        desk.begin_on_displays();
        desk.follow_prefs();
        Ok(desk)
    }

    /// Gives all strips back before any of them gets a place again: where another one still is it would lie behind that.
    fn renew_edges(&mut self) {
        self.dock_edge.iter().for_each(shell::renew);
        self.each_bar(|d| d.bar_edge.iter().for_each(shell::renew));
    }

    /// Keeps the edges of the displays free for the bars and the Dock.
    fn reserve(&mut self) {
        self.each_bar(Desk::reserve_bar);
        self.on(self.displays.dock, Desk::reserve_dock);
    }

    fn reserve_bar(&mut self) {
        if self.settings.bar.hide.on_desktop() {
            self.bar_edge = None;
        } else {
            let (d, depth) = (self.display(), (bar::HEIGHT * self.k).round() as i32);
            self.bar_edge.get_or_insert_with(|| shell::Edge::new(self.bar_layer.hwnd)).reserve(Side::Top, &d, depth);
        }
    }

    /// The edge at which the Dock stands and how much of it it keeps free, in pixels. Its layer has its place in
    /// `place_dock`, and what its glass can show in `tell_the_eye`: all three count from the corner of its display.
    fn dock_strip(&self) -> (Side, i32) {
        (self.dock.side().into(), (self.dock.reserved() * self.k).round() as i32)
    }

    /// Lets the Dock stand on its display.
    fn reserve_dock(&mut self) {
        let (d, (side, depth)) = (self.display(), self.dock_strip());
        // With the taskbar left on the screen the Dock stands on top of it.
        let alone = self.settings.hide_taskbar;
        let bottom = if self.settings.dock_hide {
            // Windows get that room too. Until its strip is gone nobody knows where the taskbar begins.
            if self.dock_edge.take().is_some() && !alone {
                shell::finish_errands();
            }
            (!alone).then(|| displays::work_bottom(&d))
        } else {
            let given = self.dock_edge.get_or_insert_with(|| shell::Edge::new(self.dock_layer.hwnd)).reserve(side, &d, depth);
            if alone { None } else { given.wait().map(|s| s.bottom - d.origin.1) }
        };
        let ground = bottom.map_or(d.size.1, |b| b.clamp(d.size.1 / 2, d.size.1));
        self.dock.set_screen((d.points().0, ground as f32 / d.k));
        self.dock_dirty = true;
    }

    fn run(mut self) {
        let mut last = Instant::now();
        let mut busy = true;
        let mut housekeeping = Instant::now();
        while !self.quit {
            unsafe {
                if !busy {
                    MsgWaitForMultipleObjectsEx(None, self.spotlight.wait_ms(1000 - now_ms()), QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                    let wake = Instant::now();
                    // The next animation frame accounts for at least one millisecond.
                    self.spotlight.waited(((wake - last).as_secs_f32() - 0.001).max(0.0));
                    last = wake;
                }
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            for e in window::take_events() {
                self.handle(e);
            }
            self.look_at_displays();
            self.give_up_waiting();
            self.on(self.displays.dock, Desk::look_after_guests);
            self.tick_clock();
            if housekeeping.elapsed() > Duration::from_secs(1) {
                housekeeping = Instant::now();
                if self.settings.hide_taskbar {
                    shell::keep_taskbar_hidden();
                }
            }
            // After a pause the first frame is an ordinary one, not a jump.
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            last = Instant::now();
            busy = self.frame(cursor(), dt);
            if busy {
                // One frame for every one the display shows. Where that does not wait, a short sleep does.
                self.beat.wait();
                if let Some(rest) = Duration::from_millis(4).checked_sub(last.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        }
    }

    /// A pixel of the desktop as a point of the display that is worked on.
    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.origin.0) as f32 / self.k, (y - self.origin.1) as f32 / self.k)
    }

    fn tick_clock(&mut self) {
        let n = unsafe { GetLocalTime() };
        let now = Moment { weekday: n.wDayOfWeek as usize, day: n.wDay as u32, month: n.wMonth as usize, hour: n.wHour as u32, minute: n.wMinute as u32, second: n.wSecond as u32 };
        self.each_bar(|d| d.bar_dirty |= d.bar.tick(now, &mut d.text));
    }

    fn rearrange_bar(&mut self) {
        self.bar.arrange(&mut self.text);
        self.bar_dirty = true;
    }

    /// Moves everything on and draws what changed, with the pointer at `p`. Returns whether another frame is needed right
    /// away.
    fn frame(&mut self, p: (i32, i32), dt: f32) -> bool {
        carry::sweep();
        #[cfg(test)]
        displays::tests::POINTER.set(Some(p));
        let walks = self.run_walk(dt);
        let leaves = self.follow_call() | walks;
        let mut busy = leaves | self.on(self.displays.dock, |d| d.run_dock(p, leaves, dt));
        self.run_own_menus();
        self.each_bar(|d| busy |= d.run_bar(p, dt));
        self.on(self.displays.dock, Desk::tell_the_eye);
        busy |= self.on(self.displays.dock, |d| d.run_spread(d.point(p.0, p.1), dt));
        busy |= self.on(self.displays.menu, |d| d.run_menu(d.point(p.0, p.1), dt));
        busy |= self.on(self.displays.dock, Desk::hear_of_programs);
        busy |= self.on(self.bin.display().unwrap_or(self.displays.dock), |d| d.run_bin(d.point(p.0, p.1), dt));
        busy |= self.run_center(self.point(p.0, p.1), dt);
        busy |= self.on(self.displays.mission, |d| d.run_mission(d.point(p.0, p.1), dt));
        if let Some(w) = &mut self.beside {
            busy = true;
            if !w.frame(&mut self.overviews, dt) {
                self.beside = None;
            }
        }
        busy |= self.on(self.displays.spotlight, |d| d.run_spotlight(d.point(p.0, p.1), dt));
        busy |= self.on(self.displays.prefs, |d| d.run_prefs(d.point(p.0, p.1), dt));
        busy |= self.on(self.switcher.display().unwrap_or(self.displays.bar), |d| d.run_switcher(d.point(p.0, p.1), dt));
        busy |= self.on(self.display_of_notes(), |d| d.run_deeds(d.point(p.0, p.1), dt));
        self.leaving.retain_mut(|m| {
            m.draw(dt, &mut self.text);
            !m.gone()
        });
        if self.leaving.is_empty()
            && let Some(c) = self.after.take()
        {
            self.execute(c);
            busy = true; // Apply any changes to the Dock or panels on the very next frame.
        }
        busy || !self.leaving.is_empty()
    }

    /// Moves the Dock on, on its display. It `leaves` when it was called to another one. Returns whether another frame is
    /// needed.
    fn run_dock(&mut self, (cx, cy): (i32, i32), leaves: bool, dt: f32) -> bool {
        let at = self.point(cx, cy);
        let away = self.follow_dock((cx, cy), dt);
        let mut busy = self.full.is_busy();
        // The search of Windows has its field right where the Dock is.
        let searching = self.snapshot.searching && self.dock.side() == DockSide::Bottom && [0, self.display().id].contains(&self.snapshot.front_display);
        let dock_slid = self.dock_drawer.step(away || leaves || searching, dt);
        if self.dock_drawer.gone() {
            self.dock_layer.hide();
            self.dock_dirty = true;
            if dock_slid {
                self.tell_the_genie();
            }
        } else {
            self.dock.held = self.menu.is_some() && self.bar.open.is_none() || self.shelf.list.waits() || self.tiles.waits();
            if self.marked.is_some() {
                if !self.dock.held && self.leaving.is_empty() {
                    self.marked = None;
                }
                self.dock_dirty |= self.dock.press(self.marked.as_deref());
            }
            let on_window = self.over_own_window(cx, cy);
            let over_dock = on_window || self.dock.covers(at.0, at.1) && self.dock.is_on_plate(at);
            busy |= self.run_drag(at) | self.run_line(at, over_dock);
            self.meet_tile(at);
            let named = self.dock.is_named();
            let moved = self.dock.step(dt, (over_dock && self.menu.is_none() && self.spread.is_none()).then_some(at));
            if let Some(eye) = self.eye.as_ref().filter(|_| !named && self.dock.is_named()) {
                eye.send(behind::Ask::Name);
            }
            if moved || self.dock_dirty {
                busy = true;
                self.draw_dock();
            } else if dock_slid {
                // It is the same picture, only further up or down.
                busy = true;
                self.place_dock();
            } else if over_dock && !busy {
                // With a still pointer, a mouse move or leave wakes the message loop. While covered by
                // another window or when tracking fails, we must still sample it ourselves.
                busy = !window::watch_leave(self.dock_layer.hwnd, on_window);
            }
        }
        busy
    }

    /// Says where the Dock is, whenever that changes.
    fn tell_the_eye(&mut self) {
        let Some(eye) = &self.eye else { return };
        // While its size changes with every frame the glass goes on with what it has.
        if self.dock.is_pulled() {
            return;
        }
        let there = (!self.dock_drawer.gone() || self.full.expects_dock()) && !self.dock.is_empty();
        let place = there.then(|| {
            // In steps, so that an icon that grows into the Dock does not change it with every frame.
            let steps = |from: f32, to: f32, step: f32| ((from / step).floor() * step, (to / step).ceil() * step);
            let upright = self.dock.side().is_upright();
            let px = |r: Rect| {
                let r = r.scale(self.k);
                let (left, right) = if upright { (r.x, r.right().ceil()) } else { steps(r.x, r.right(), 64.0) };
                let (top, bottom) = if upright { steps(r.y, r.bottom(), 64.0) } else { (r.y, r.bottom().ceil()) };
                (left.max(0.0) as i32, top.max(0.0) as i32, (right as i32).min(self.screen.0), (bottom as i32).min(self.screen.1))
            };
            let (seen, names) = self.dock.looks_at(BLUR);
            behind::Place {
                display: self.display().id,
                origin: self.origin,
                plate: px(self.dock.reach()),
                seen: px(seen),
                names: px(names),
                dark: self.snapshot.dark,
                blur: BLUR * self.k,
            }
        });
        if place != self.place {
            self.place = place;
            eye.send(behind::Ask::Place(place));
        }
    }

    /// Says where the icons are, whenever the Dock is drawn anew or moves.
    fn tell_the_genie(&self) {
        let Some(genie) = &self.genie else { return };
        // One that hides over the desktop has its icons right behind the edge.
        let out = self.dock_drawer.offset();
        let there = out == 0.0 || self.settings.dock_hide && full::stage_on(self.display().id) == 0;
        let (dx, dy) = self.dock.towards_edge(out * self.dock.rises());
        let (x, y) = (self.origin.0 as f32, self.origin.1 as f32);
        let icons = if there {
            self.dock.icon_places().filter(|(t, _)| t.running || t.kind == Kind::Miniature)
                .map(|(t, r)| (t.key.clone(), r.shift(dx, dy).scale(self.k).shift(x, y))).collect()
        } else {
            Vec::new()
        };
        let (from, size) = if self.dock.side() == DockSide::Bottom { (y, self.screen.1) } else { (x, self.screen.0) };
        genie.send(genie::Ask::Dock(icons, ((self.dock.brink() + dx + dy) * self.k).clamp(0.0, size as f32) + from, self.dock.side()));
    }

    /// Brings windows to the front, the first one on top. Minimized ones fly out of the Dock.
    fn bring(&self, windows: &[isize]) {
        if !self.genie.as_ref().is_some_and(|g| g.send(genie::Ask::Restore(windows.to_vec()))) {
            actions::activate(windows);
        }
    }

    fn put_away(&self, windows: &[isize]) {
        if !self.genie.as_ref().is_some_and(|g| g.send(genie::Ask::Minimize(windows.to_vec()))) {
            actions::minimize(windows);
        }
    }

    /// Whether the Dock is really what lies under the pointer, and not a window in front of it.
    fn over_own_window(&self, x: i32, y: i32) -> bool {
        unsafe { WindowFromPoint(POINT { x, y }) == self.dock_layer.hwnd }
    }

    fn draw_dock(&mut self) {
        if self.dock.is_empty() {
            return;
        }
        if !self.displays.is_here(self.displays.dock) {
            return self.on(self.displays.dock, Desk::draw_dock);
        }
        self.dock_dirty = false;
        let win = self.dock.window();
        let (w, h) = ((win.w * self.k).ceil() as i32, (win.h * self.k).ceil() as i32);
        if (self.dock_canvas.w, self.dock_canvas.h) != (w, h) {
            self.dock_canvas = Canvas::new(w, h);
        }
        self.dock.paint(&mut self.dock_canvas, &mut self.text, &self.panes, self.k);
        self.place_dock();
    }

    fn place_dock(&mut self) {
        let (win, w, h) = (self.dock.window(), self.dock_canvas.w, self.dock_canvas.h);
        let out = (self.dock_drawer.offset() * self.dock.rises() * self.k).round() as i32;
        self.tell_the_genie();
        let (x, y) = self.corner(win);
        match self.dock.side() {
            DockSide::Bottom => self.dock_layer.show_rows(&self.dock_canvas, x, y + out, 0, h - out),
            DockSide::Left => self.dock_layer.show_columns(&self.dock_canvas, x, y, out, w - out),
            // Rounded up it could reach a column into the next display.
            DockSide::Right => self.dock_layer.show_columns(&self.dock_canvas, x + out, y, 0, (w - out).min(self.origin.0 + self.screen.0 - x - out)),
        }
    }

    fn draw_bar(&mut self) {
        self.bar_dirty = false;
        let (w, h) = (self.screen.0, (bar::HEIGHT * self.k).round() as i32);
        if (self.bar_canvas.w, self.bar_canvas.h) != (w, h) {
            self.bar_canvas = Canvas::new(w, h);
        }
        self.bar.paint(&mut self.bar_canvas, &mut self.text, self.k);
        crate::ui::displays::fade(&mut self.bar_canvas, self.awake.value());
        let up = (self.bar_drawer.offset() * h as f32).round() as i32;
        self.bar_layer.show_rows(&self.bar_canvas, self.origin.0, self.origin.1, up, h - up);
    }

    /// The display that a window of Orchard is on.
    fn display_with(&self, window: isize) -> usize {
        let d = &self.displays;
        if window == self.dock_layer.id() || self.owns_spread(window) {
            d.dock
        } else if self.menu.as_ref().is_some_and(|m| m.owns(window)) {
            d.menu
        } else if self.mission.as_ref().is_some_and(|m| m.id() == window) {
            d.mission
        } else if self.spotlight.owns(window) {
            d.spotlight
        } else if self.prefs.owns(window) {
            d.prefs
        } else if self.bin.owns(window) {
            self.bin.display().unwrap_or(d.dock)
        } else if self.switcher.owns(window) {
            self.switcher.display().unwrap_or(d.bar)
        } else if self.owns_note(window) {
            self.display_of_notes()
        } else {
            // The bar and what opens from it: Control Center and the menu under the green button.
            d.bar
        }
    }

    fn on_mouse(&mut self, window: isize, input: Input, (x, y): (i32, i32)) {
        let at = self.point(x, y);
        if window == self.bar_layer.id() {
            self.on_bar(input, at);
        } else if window == self.dock_layer.id() {
            self.on_dock(input, at);
        } else if self.center.as_ref().is_some_and(|c| c.layer.id() == window) {
            self.on_center(input, at);
        } else if self.mission.as_ref().is_some_and(|m| m.id() == window) {
            self.on_mission(input, at);
        } else if self.spotlight.owns(window) {
            self.on_spotlight(input, at);
        } else if self.prefs.owns(window) {
            self.on_prefs(input, (x, y));
        } else if self.editor.owns(window) {
            self.on_gallery(input, at);
        } else if self.owns_note(window) {
            self.on_note(window, input, at);
        } else if self.bin.owns(window) {
            self.on_bin(input, at);
        } else if self.owns_spread(window) {
            self.on_spread(input, at);
        } else if self.switcher.owns(window) {
            self.on_switcher(input, at);
        } else if self.on_tiles(window, input, at) {
        } else if matches!(input, Input::LeftUp | Input::RightUp) {
            self.on_menu(at);
        }
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Mouse(window, input, x, y) => {
                match self.displays.idle_bar(window) {
                    // With a press that display is in use, and what was pressed is done.
                    Some(i) if matches!(input, Input::LeftDown | Input::RightDown) => self.wake_bar(i),
                    Some(i) => return self.with_bar(i, |d| d.on_mouse(window, input, (x, y))),
                    None => {}
                }
                self.on(self.display_with(window), |d| d.on_mouse(window, input, (x, y)));
            }
            Event::News => {
                let mut tiles = false;
                while let Ok(n) = self.news.try_recv() {
                    match n {
                        News::Desktop(s) => self.take_snapshot(s),
                        // What was looked at before the last click would take it back for a moment.
                        News::Controls(done, mut s) if done >= self.asked => {
                            s.stage = Some(self.stage.is_on());
                            if let Some(c) = &mut self.center {
                                c.center.set_state(s.clone());
                            }
                            self.controls = s;
                            self.level_news();
                            self.gallery_news();
                        }
                        News::Controls(..) => {}
                        News::Keep(path, program) => self.keep_item(path, program),
                        News::Miniature(key, icon) => tiles |= self.minis.receive(&key, icon),
                        News::Counts(all) => {
                            self.counts = all;
                            tiles = true;
                        }
                        News::Behind(behind::Seen::Plate(p)) => {
                            self.live = p.is_some();
                            self.panes.plate = p.map_or_else(|| self.wall.plate.clone(), Arc::new);
                            self.dock_dirty = true;
                        }
                        News::Behind(behind::Seen::Name(p)) => {
                            self.panes.label = Arc::new(p);
                            self.dock_dirty = true;
                        }
                        News::Wallpaper(id, b) => {
                            if let Some(i) = self.displays.set_paper(id, b, &mut self.backdrop) {
                                self.with_bar(i, Desk::refresh_bar_glass);
                                if i == self.displays.dock {
                                    self.on(i, Desk::refresh_dock_glass);
                                }
                                self.prefs.refresh();
                            }
                        }
                        News::Search(found) => self.spotlight_news(found),
                        News::Shelf(told) => self.on(self.displays.dock, |d| d.shelf_news(told)),
                    }
                }
                if tiles {
                    self.refresh_tiles();
                }
            }
            Event::Scroll(window, notches) if self.owns_spread(window) => self.on_spread_wheel(window, notches),
            Event::Scroll(window, notches) if self.menu.as_ref().is_some_and(|m| m.owns(window)) => {
                let (x, y) = cursor();
                let at = self.on(self.displays.menu, |d| d.point(x, y));
                self.menu.iter_mut().for_each(|m| m.wheel(at, notches));
            }
            Event::Scroll(window, notches) if self.prefs.owns(window) => self.prefs.wheel(notches),
            Event::Scroll(window, notches) if self.editor.owns(window) => {
                let (x, y) = cursor();
                self.gallery_wheel(self.point(x, y), notches);
            }
            Event::Key(vk, mods) if self.editor.has_keys() => self.gallery_key(vk, mods),
            Event::Char(c) if self.editor.has_keys() => self.gallery_letter(c),
            Event::Unfocused(window) if self.editor.owns(window) => self.gallery_left(window),
            Event::Close(window) if self.editor.owns(window) => self.stop_editing(),
            Event::HotKey(key) if self.level.owns(key) => self.level_key(key),
            Event::Key(vk, _) if self.bin.has_keys() => self.bin_key(vk),
            Event::Key(vk, mods) if self.prefs.has_keys() => self.on(self.displays.prefs, |d| d.prefs_key(vk, mods)),
            Event::Close(window) if self.prefs.owns(window) => self.prefs.close(),
            // The windows are chosen with the mouse: they are shown where that is.
            Event::HotKey(k) if WALK_KEYS.contains(&k) => self.on(self.displays.at_pointer(), |d| d.go_beside(k == WALK_KEYS[1])),
            Event::HotKey(MISSION_KEY) => self.on(self.displays.at_pointer(), Desk::toggle_mission),
            Event::HotKey(id) if self.switcher.has_key(id) => self.other_window(id),
            // Spotlight comes to the display with the window in front: what is typed goes there.
            Event::HotKey(_) | Event::Key(..) | Event::Char(_) | Event::Scroll(..) | Event::Unfocused(_) | Event::Close(_) => self.spotlight_event(e),
            // Every window of Orchard is told: it is looked at once for all of them.
            Event::Display => {
                self.displays.have_changed();
                self.stage.refresh();
            }
            Event::NewShell => {
                if self.settings.hide_taskbar {
                    shell::hide_taskbar();
                    self.watch = shell::Watch::new();
                }
                self.overviews.renew();
                self.renew_edges();
                self.reserve();
            }
            Event::Picture => {
                save_picture(&self.dock_canvas);
                let notes = trace::take();
                let _ = std::fs::write(std::env::temp_dir().join("orchard-times.txt"), trace::summary(&notes));
            }
            Event::Quit => self.quit = true,
        }
    }

    fn refresh_glass(&mut self) {
        self.on(self.displays.dock, Desk::refresh_dock_glass);
        self.each_bar(Desk::refresh_bar_glass);
        self.prefs.refresh();
        self.renew_center();
    }

    fn refresh_dock_glass(&mut self) {
        self.wall = Panes::new(&self.backdrop, self.snapshot.dark);
        self.panes.label = self.wall.label.clone();
        if !self.live {
            self.panes.plate = self.wall.plate.clone();
        }
        self.dock.dark = self.snapshot.dark;
        self.dock_dirty = true;
    }

    /// The ground of the bar for this wallpaper and these colours.
    fn refresh_paper(&mut self) {
        self.bar.paper = Some(Arc::new(bar::paper(&self.backdrop, self.snapshot.dark, self.screen.0, self.k)));
    }

    fn take_snapshot(&mut self, mut s: Snapshot) {
        self.expect_front(&mut s);
        // The worker has looked a moment ago: this may have changed since.
        s.fullscreen = full::stage_on(self.display().id) != 0;
        let old = std::mem::replace(&mut self.snapshot, s);
        self.spotlight.look(self.displays.sharpest(), self.snapshot.dark);
        self.stage.look(&self.snapshot.looks);
        if old.dark != self.snapshot.dark {
            self.refresh_glass();
        }
        // Changes to titles matter only for individual minimized windows.
        let windows = self.check_minis();
        let others = old.apps.iter().map(|a| &a.id).ne(self.snapshot.apps.iter().map(|a| &a.id));
        if self.tiles_late || windows || others || !Arc::ptr_eq(&old.looks, &self.snapshot.looks) {
            self.refresh_tiles();
        }
        // Alt+Tab and the like: the menu belonged to the window that was in front.
        let went = old.front_window != 0 && old.front_window != self.snapshot.front_window;
        if (self.menu.is_some() || self.center.is_some()) && went && !self.editor.explains(old.front_window, self.snapshot.front_window) {
            self.close_menu();
        }
        if old.front_window != 0 && old.front_window != self.snapshot.front_window {
            self.close_spread();
        }
        self.follow_front(old.front_window);
        self.each_bar(Desk::tell_bar);
        self.tell_the_switcher();
    }

    /// Lets the bar in hand say what is known now.
    fn tell_bar(&mut self) {
        let s = &self.snapshot;
        let (window, program) = self.front_here();
        let mut app = program.and_then(|f| s.looks.get(f)).map_or("Finder".to_string(), |l| l.name.clone());
        if self.prefs.is_front(window) {
            app = t("Настройки", "Settings").into();
        }
        if !self.displays.is_used() {
            // Its program is asked for its menus once it is in front.
            self.bar_dirty |= self.bar.set_own(Vec::new(), false, &mut self.text);
        }
        let new = bar::Status { app, now: self.bar.status.now, battery: s.battery, net: Some(s.net), volume: s.volume };
        if new != self.bar.status {
            let first = self.bar.status.net.is_none();
            self.bar.status = new;
            self.rearrange_bar();
            if first {
                self.bar.settle();
            }
        }
        let go = self.finder.is_some() && finder::is_own(window);
        if go != self.bar.go {
            self.bar.go = go;
            self.rearrange_bar();
        }
        self.show_lights();
    }

    fn refresh_tiles(&mut self) {
        // Nothing jumps about under an icon in the hand: what is new waits until that is let go.
        self.tiles_late = self.dock.carries() || self.guests.postpone();
        if self.tiles_late {
            return;
        }
        let s = &self.snapshot;
        let finder = worker::finder();
        let running: HashMap<&str, usize> = s.apps.iter().map(|a| (a.id.as_str(), a.windows.len())).collect();
        let tile = |id: &str| {
            let look = s.looks.get(id);
            Tile {
                key: id.to_string(),
                name: look.map_or_else(String::new, |l| l.name.clone()),
                kind: Kind::App,
                icon: look.and_then(|l| l.icon.clone()),
                running: running.contains_key(id) || id == finder,
                count: self.counts.iter().find(|c| c.is_of(id)).map_or(0, |c| c.number),
                grip: Grip::Fixed,
            }
        };
        let mut tiles = vec![tile(&finder)];
        if self.settings.dock_apps {
            tiles.push(tile(APPS));
        }
        tiles.extend(self.pins.iter().map(|p| Tile { grip: Grip::Kept, ..tile(&p.id) }));
        let mut others: Vec<&str> = s.apps.iter().map(|a| a.id.as_str()).filter(|id| *id != finder && !self.pins.iter().any(|p| p.id == *id)).collect();
        others.sort_by_key(|id| self.hand.order.iter().position(|o| o == id).unwrap_or(usize::MAX));
        tiles.extend(others.into_iter().map(|id| Tile { grip: Grip::Running, ..tile(id) }));
        tiles.push(Tile { key: "|".into(), name: String::new(), kind: Kind::Separator, icon: None, running: false, count: 0, grip: Grip::Fixed });
        tiles.extend(self.shelf.tiles());
        tiles.extend(self.minis.tiles());
        tiles.push(tile(TRASH));
        self.dock.set_tiles(tiles);
        self.dock_dirty = true;
        if self.dock_drawer.gone() {
            self.on(self.displays.dock, |d| d.tell_the_genie());
        }
    }

    fn windows_of(&self, id: &str) -> Vec<isize> {
        if mini::is_key(id) {
            return self.minis.window(id).into_iter().collect();
        }
        self.snapshot.apps.iter().find(|a| a.id == id).map_or(Vec::new(), |a| a.windows.iter().map(|w| w.hwnd).collect())
    }

    fn on_dock(&mut self, input: Input, at: (f32, f32)) {
        let hit = self.dock.hit(at.0, at.1).map(|(t, r)| (t.key.clone(), r));
        match input {
            // The chevron only closes what is open over it.
            Input::LeftDown if hit.as_ref().is_some_and(|h| self.is_spread(&h.0)) => self.close_spread(),
            Input::LeftDown if self.menu.is_none() && self.center.is_none() => {
                self.close_spread();
                // A list that has still not come is not wanted any more.
                self.shelf.end_list();
                self.tiles.forget();
                if hit.is_none() && self.touch_line(at) {
                    return;
                }
                self.pressed = hit.map(|h| h.0);
                self.touch_dock(at);
                self.dock.press(self.pressed.as_deref());
                self.dock_dirty = true;
            }
            Input::LeftUp => {
                // Else the next click on another window of Orchard would still come here.
                drag::release();
                if self.let_go(false) || self.leave_line() {
                    return;
                }
                let pressed = self.pressed.take();
                self.dock.press(None);
                self.dock_dirty = true;
                if let Some((id, _)) = hit.filter(|h| pressed.as_ref() == Some(&h.0)) {
                    self.open_tile(&id);
                }
            }
            Input::RightUp => {
                if let Some((id, _)) = hit {
                    self.ask_tile_menu(&id);
                } else {
                    self.open_line_menu(at);
                }
            }
            _ => {}
        }
    }

    /// Darkens the icon whose menu is about to open.
    fn mark_icon(&mut self, id: &str) {
        self.bar.open = None;
        // The menu takes the place of the name, which must not be in the glass of the menu any more.
        self.dock.held = true;
        self.marked = Some(id.to_string());
        self.dock.press(Some(id));
        self.dock.step(0.001, None);
        self.draw_dock();
        let _ = unsafe { DwmFlush() };
    }

    fn open_tile(&mut self, id: &str) {
        self.close_mission(self.windows_of(id).first().copied());
        match id {
            _ if mini::is_key(id) => {
                if let Some(window) = self.minis.window(id) {
                    self.bring(&[window]);
                }
            }
            _ if Shelf::is_key(id) => self.open_shelf(id),
            APPS => self.toggle_spotlight(View::Apps),
            TRASH => actions::open("shell:RecycleBinFolder"),
            _ => {
                let windows = self.windows_of(id);
                if let Some(f) = self.finder.as_ref().filter(|_| id == worker::finder()) {
                    let own: Vec<isize> = windows.into_iter().filter(|w| finder::is_own(*w)).collect();
                    return if own.is_empty() { f.open(None) } else { self.bring(&own) };
                }
                if !windows.is_empty() {
                    return self.bring(&windows);
                }
                // The file manager always runs: it opens a window without a hop, as on the Mac.
                if id != worker::finder() {
                    self.dock.launch(id);
                }
                let (pin, own) = (self.pins.iter().find(|p| p.id == id).map(|p| p.target.clone()), apps::shell_name(id));
                // A shortcut that was carried here from the desktop may have been thrown away since. One on a server takes
                // its time to say so.
                actions::aside(move || {
                    let there = |t: &String| !t.to_lowercase().ends_with(".lnk") || std::path::Path::new(t).exists();
                    actions::open(pin.filter(there).unwrap_or(own));
                });
            }
        }
    }

    fn tile_menu(&self, id: &str) -> Vec<Item<Command>> {
        let own = |c: fn(String) -> Command| c(id.to_string());
        if let Some(items) = self.shelf.menu(id) {
            return items;
        }
        if mini::is_key(id) {
            return vec![Item::new(t("Развернуть", "Restore"), own(Command::Tile)), Item::new(t("Закрыть окно", "Close Window"), own(Command::Close))];
        }
        if id == TRASH {
            let empty = t("Очистить Корзину", "Empty Trash");
            return vec![Item::new(t("Открыть", "Open"), own(Command::Tile)), Item::separator(), if self.snapshot.full_bin { Item::new(empty, Command::EmptyTrash) } else { Item::dead(empty) }];
        }
        if id == APPS {
            return vec![
                Item::new(t("Удалить из Dock", "Remove from Dock"), Command::Dock(place::Set::Apps(false))),
                Item::new(t("Показать приложения", "Show Apps"), own(Command::Tile)),
            ];
        }
        self.program_menu(id)
    }

    fn on_bar(&mut self, input: Input, at: (f32, f32)) {
        let Some((part, r)) = self.bar.hit(at.0, at.1) else {
            match input {
                Input::LeftDown => self.close_menu(),
                Input::RightUp => self.open_prefs(),
                _ => {}
            }
            return;
        };
        if part.light().is_some() {
            return self.on_light(input, part);
        }
        match input {
            Input::LeftDown if part == Part::Search => self.toggle_spotlight(View::All),
            // The panel for sound first goes back into its tile.
            Input::LeftDown if self.bar.open == Some(part) => {
                if !self.center.as_mut().is_some_and(|c| c.center.collapse()) {
                    self.close_menu();
                }
            }
            Input::LeftDown if part == Part::Controls || part == Part::Volume && self.controls.sound.is_some() || part == Part::Network && self.controls.wifi.is_some() => self.open_center(part, r.x),
            Input::LeftDown if part.has_menu() => self.open_part(part, r.x),
            Input::LeftDown => {
                self.close_menu();
                self.bar.flash(part);
                self.bar_dirty = true;
                match part {
                    Part::Volume => actions::press(actions::CONTROLS),
                    Part::Clock => actions::press(actions::CALENDAR),
                    Part::Network => actions::open(network_page(self.snapshot.net.via)),
                    Part::Battery => actions::open("ms-settings:powersleep"),
                    _ => {}
                }
            }
            Input::Wheel(n) if part == Part::Volume => {
                let _ = self.ask.send(Ask::Volume(n));
            }
            _ => {}
        }
    }

    fn open_part(&mut self, part: Part, x: f32) {
        if self.open_own(part, x) {
            return;
        }
        let items = self.bar_menu(part);
        self.open_menu(items, x, bar::HEIGHT + 2.0, false);
        self.bar.open = Some(part);
        self.bar_dirty = true;
    }

    fn bar_menu(&self, part: Part) -> Vec<Item<Command>> {
        use actions::*;
        let keys = |ru, en, keys: Keys, hint| Item::new(t(ru, en), Command::Keys(keys)).hint(hint);
        let line = Item::separator;
        if let Some(items) = self.finder.as_ref().and_then(|f| f.menu(part, self.snapshot.front_window)) {
            return items.into_iter().map(|i| i.map(Command::Finder)).collect();
        }
        // With only the desktop in front there is nothing that could be closed or edited.
        if part == Part::More {
            return self.hidden_menus();
        }
        let front = self.snapshot.front.clone();
        let name = self.bar.status.app.clone();
        let with_app = |item: Item<Command>| if front.is_some() { item } else { Item::dead(item.text) };
        let full = full::is_stage(self.snapshot.front_window);
        if part != Part::Logo && self.prefs.is_front(self.snapshot.front_window) {
            return prefs::menu(part);
        }
        match part {
            Part::Logo => {
                let auto = system::starts_with_windows();
                vec![
                    Item::new(t("Об этом компьютере", "About This PC"), Command::Open("ms-settings:about".into())),
                    line(),
                    Item::new(t("Системные настройки…", "System Settings…"), Command::Open("ms-settings:".into())),
                    Item::new(t("Магазин приложений", "App Store"), Command::Open("ms-windows-store:".into())),
                    line(),
                    Item::new(t("Завершить принудительно…", "Force Quit…"), Command::Open("taskmgr.exe".into())).hint("Ctrl+Shift+Esc"),
                    line(),
                    Item::new(t("Режим сна", "Sleep"), Command::Power(Power::Sleep)),
                    Item::new(t("Перезагрузить…", "Restart…"), Command::Power(Power::Restart)),
                    Item::new(t("Выключить…", "Shut Down…"), Command::Power(Power::ShutDown)),
                    line(),
                    Item::new(t("Заблокировать экран", "Lock Screen"), Command::Power(Power::Lock)).hint("Win+L"),
                    Item::new(t("Завершить сеанс…", "Log Out…"), Command::Power(Power::LogOut)),
                    line(),
                    Item::new(t("Запускать Orchard при входе", "Open Orchard at Login"), Command::Autostart(!auto)).checked(auto),
                    Item::new(t("Менеджер сцены", "Stage Manager"), Command::StageManager).checked(self.stage.is_on()),
                    Item::new(t("Настройки строки меню…", "Menu Bar Settings…"), Command::BarSettings),
                    Item::new(t("Настройки Orchard…", "Orchard Settings…"), settings_file()),
                    Item::new(t("Завершить Orchard", "Quit Orchard"), Command::Quit),
                ]
            }
            Part::App => {
                let id = front.clone().unwrap_or_default();
                let mut items = vec![
                    with_app(Item::new(format!("{} {name}", t("Скрыть", "Hide")), Command::Hide(id.clone()))),
                    with_app(Item::new(t("Скрыть остальные", "Hide Others"), Command::HideOthers)),
                    Item::new(t("Показать все", "Show All"), Command::ShowAll),
                    line(),
                ];
                items.push(with_app(Item::new(format!("{} {name}", t("Завершить", "Quit")), Command::Close(id))));
                items
            }
            Part::File => [
                keys("Новый", "New", NEW, "Ctrl+N"),
                keys("Открыть…", "Open…", OPEN, "Ctrl+O"),
                line(),
                keys("Закрыть окно", "Close Window", CLOSE_WINDOW, "Alt+F4"),
                keys("Сохранить", "Save", SAVE, "Ctrl+S"),
                keys("Сохранить как…", "Save As…", SAVE_AS, "Ctrl+Shift+S"),
                line(),
                keys("Напечатать…", "Print…", PRINT, "Ctrl+P"),
            ]
            .map(|i| if i.text.is_empty() { i } else { with_app(i) })
            .into(),
            Part::Edit => [
                keys("Отменить", "Undo", UNDO, "Ctrl+Z"),
                keys("Повторить", "Redo", REDO, "Ctrl+Y"),
                line(),
                keys("Вырезать", "Cut", CUT, "Ctrl+X"),
                keys("Скопировать", "Copy", COPY, "Ctrl+C"),
                keys("Вставить", "Paste", PASTE, "Ctrl+V"),
                keys("Выбрать все", "Select All", ALL, "Ctrl+A"),
                line(),
                keys("Найти…", "Find…", FIND, "Ctrl+F"),
            ]
            .map(|i| if i.text.is_empty() { i } else { with_app(i) })
            .into(),
            Part::View => vec![
                with_app(keys("Увеличить", "Zoom In", LARGER, "Ctrl++")),
                with_app(keys("Уменьшить", "Zoom Out", SMALLER, "Ctrl+-")),
                with_app(keys("Фактический размер", "Actual Size", ACTUAL, "Ctrl+0")),
                line(),
                with_app(if full { keys("Выйти из полноэкранного режима", "Exit Full Screen", FULL, "F11") } else { keys("Во весь экран", "Enter Full Screen", FULL, "F11") }),
            ],
            Part::Window => {
                // Orchard's own finder can do more, but it cannot be minimized while it fills the display.
                let own = self.finder.as_ref().and_then(|f| f.placing(self.snapshot.front_window));
                let away = Item::new(t("Убрать в Dock", "Minimize"), Command::Minimize);
                let mut items = vec![if full && own.is_some() { Item::dead(away.text) } else { with_app(away) }];
                match own {
                    Some(rows) => items.extend(rows.into_iter().map(|i| i.map(Command::Finder))),
                    None => items.push(with_app(Item::new(t("Изменить масштаб", "Zoom"), Command::Zoom))),
                }
                let id = self.snapshot.front_window;
                if self.settings.split_view && split::is_on()
                    && let Some(row) = split_item(id, full, split::is_half(id), split::is_choosing())
                {
                    items.extend([line(), row]);
                }
                items.extend([line(), keys("Обзор задач", "Task View", TASK_VIEW, "Win+Tab")]);
                if let Some(app) = front.and_then(|f| self.snapshot.apps.iter().find(|a| a.id == f)) {
                    items.push(line());
                    let top = self.snapshot.front_window;
                    items.extend(app.windows.iter().take(12).map(|w| Item::new(w.title.clone(), Command::Activate(w.hwnd)).checked(w.hwnd == top)));
                }
                items
            }
            _ => vec![with_app(keys("Справка программы", "App Help", HELP, "F1")), Item::new(t("Справка Windows", "Windows Help"), Command::Open("https://support.microsoft.com/windows".into()))],
        }
    }

    fn open_menu(&mut self, items: Vec<Item<Command>>, x: f32, y: f32, up: bool) {
        // Another menu goes at once: two sheets would show through each other, and the glass of the new one would have
        // the old one on it. What the screen shows changes only with its next frame.
        self.clear_the_screen();
        let points = self.points();
        let mut menu = Menu::new(items, x, y, up, points, &mut self.text);
        menu.dark = self.snapshot.dark;
        if up {
            // What opens from the Dock stays between it and the menu bar.
            menu.wait = menu::DOCK_BRANCH;
            menu.keep_between(bar::HEIGHT + 6.0, self.dock.rest().y - 6.0);
        } else {
            menu.keep_between(y, points.1 - 6.0);
        }
        // The buttons as they are now: only a new click elsewhere closes the menu.
        self.watch_buttons();
        self.menu = Popup::show(menu, self.origin, points, self.k);
        self.displays.menu = self.displays.here();
    }

    /// Takes everything away at once that Orchard has opened: it must not be on a picture of the screen that is taken now.
    fn clear_the_screen(&mut self) {
        self.close_menu();
        if !self.leaving.is_empty() | self.fading.take().is_some() | self.spotlight.drop_now() | self.spread.take().is_some() | self.lights.clear() | self.editor.drop_now() {
            self.dock.set_opened(None);
            self.leaving.clear();
            let _ = unsafe { DwmFlush() };
        }
    }

    fn close_menu(&mut self) {
        self.close_center();
        self.let_menu_go(false);
    }

    fn open_center(&mut self, part: Part, x: f32) {
        self.clear_the_screen();
        // A Dock at the right edge stays free.
        let (k, points) = (self.k, (self.free().2, self.points().1));
        let state = self.dressed();
        let center = match part {
            Part::Volume => Center::panel_of(control::Kind::Sound, state, points, x),
            Part::Network => Center::panel_of(control::Kind::Wifi, state, points, x),
            _ => Center::new(state, self.editor.layout(), points),
        };
        let win = center.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let (x, y) = self.corner(win);
        let shot = window::capture(x, y, w, h);
        let panes = control::Panes::new(&Backdrop::new(w as usize, h as usize, &shot, center::BLUR * k), (win.x * k, win.y * k));
        self.editor.keep(shot, w);
        if let Ok(layer) = Layer::new(w!("Orchard Control Center")) {
            self.watch_buttons();
            self.center = Some(OpenCenter { center, layer, origin: self.origin, k, panes, canvas: Canvas::new(w, h) });
            self.bar.open = Some(part);
            self.bar_dirty = true;
            self.ask_control(controls::Ask::Watch(true));
        }
    }

    /// The buttons as they are now: only a new click counts for what has just been opened.
    fn watch_buttons(&mut self) {
        self.buttons = (held(VK_LBUTTON), held(VK_RBUTTON));
        tapped();
    }

    fn close_center(&mut self) {
        if let Some(mut c) = self.center.take() {
            c.center.close();
            c.layer.let_clicks_through();
            self.controls = c.center.state().clone();
            self.fading = Some(c);
            self.bar.open = None;
            self.bar_dirty = true;
            self.ask_control(controls::Ask::Watch(false));
            self.close_gallery();
        }
    }

    fn ask_control(&mut self, a: controls::Ask) {
        self.asked += 1;
        let _ = self.ask_controls.send((self.asked, a));
    }

    /// Follows the pointer while Control Center is open. Returns whether another frame is needed.
    fn run_center(&mut self, at: (f32, f32), dt: f32) -> bool {
        if let Some(c) = &mut self.fading {
            c.step(dt, &mut self.text);
            if c.center.gone() {
                self.fading = None;
            }
        }
        let more = self.run_level(dt) | self.run_arranging(at, dt);
        let Some(c) = &mut self.center else { return self.fading.is_some() || more };
        let now = (held(VK_LBUTTON), held(VK_RBUTTON));
        let act = c.center.point(at.0, at.1, now.0);
        c.step(dt, &mut self.text);
        let clicked = tapped() || now.0 && !self.buttons.0 || now.1 && !self.buttons.1;
        self.buttons = now;
        let outside = !c.center.inside(at.0, at.1) && self.bar.hit(at.0, at.1).is_none() && !self.editor.covers(at);
        if held(VK_ESCAPE) && !self.editor.keeps_escape() || clicked && outside {
            self.close_menu();
        }
        if let Some(a) = act {
            self.control(a);
        }
        true
    }

    fn on_center(&mut self, input: Input, at: (f32, f32)) {
        let Some(c) = &mut self.center else { return };
        let act = match input {
            // With the menu of a tile open a click next to that only closes it.
            Input::LeftDown if !self.editor.has_menu() => {
                // A slider or a tile in the hand goes on also where the window ends.
                drag::hold(&c.layer);
                c.center.press(at.0, at.1)
            }
            Input::LeftUp => {
                drag::release();
                c.center.release(at.0, at.1)
            }
            Input::Wheel(n) => c.center.wheel(at.0, at.1, n),
            Input::RightUp => return self.open_size_menu(at),
            _ => None,
        };
        if let Some(a) = act {
            self.control(a);
        }
    }

    /// Does what was clicked in Control Center, which already shows it.
    fn control(&mut self, act: Act) {
        use control::Kind;
        use controls::Ask as Do;
        let Some(c) = &self.center else { return };
        let s = c.center.state();
        let page = |kind| center::page_of(kind, self.controls.net.via);
        let (ask, page) = match act {
            Act::Toggle(Kind::Wifi) => (Some(Do::Wifi(s.wifi.as_ref().is_some_and(|w| w.0))), ""),
            Act::Toggle(Kind::Bluetooth) => (Some(Do::Bluetooth(s.bluetooth == Some(true))), ""),
            Act::Toggle(Kind::Focus) => (Some(Do::Focus(s.focus == Some(true))), ""),
            Act::Toggle(Kind::Mic) => (Some(Do::Mic(s.mic == Some(true))), ""),
            Act::Toggle(Kind::Stage) => return self.toggle_stage(),
            Act::Toggle(_) => (Some(Do::Dark(s.dark)), ""),
            Act::Level(Kind::Display, v) => (Some(Do::Display(v)), ""),
            Act::Level(_, v) => (Some(Do::Sound(v)), ""),
            Act::Output(i) => (s.outputs.get(i).map(|o| Do::Output(o.id.clone())), ""),
            Act::Previous => (Some(Do::Previous), ""),
            Act::Play => (Some(Do::Play), ""),
            Act::Next => (Some(Do::Next), ""),
            // Windows asks for the password of a network that it does not know, and other devices than headphones connect
            // by themselves.
            Act::Join(i) => match s.networks.as_ref().and_then(|n| n.get(i)).map(|n| n.profile.clone()) {
                Some(Some(profile)) => (Some(Do::Join(profile)), ""),
                _ => (None, "ms-availablenetworks:"),
            },
            Act::Connect(i) => match s.gadgets.as_ref().and_then(|g| g.get(i)).filter(|g| g.ours) {
                Some(g) => (Some(Do::Connect(g.id.clone())), ""),
                None => (None, page(Kind::Bluetooth)),
            },
            Act::Reveal => (None, "ms-settings:privacy-location"),
            Act::Details(kind) => (None, page(kind)),
            // With a cable the tile is about that, but its panel is still the one for Wi-Fi.
            Act::More(Kind::Wifi) => (None, "ms-settings:network-wifi"),
            Act::More(kind) => (None, page(kind)),
            Act::Timer(minutes) => return self.set_timer(minutes),
            Act::Edit => return self.edit_tiles(),
            Act::Arranged => return self.keep_tiles(),
            Act::PinToBar(kind) => return self.show_sign(kind, true),
            Act::Run(kind) => return self.run_tile(kind),
        };
        if let Some(ask) = ask {
            self.ask_control(ask);
        } else if !page.is_empty() {
            // The rest leads somewhere else.
            self.close_menu();
            actions::open(page);
        }
    }

    /// All windows at a glance. Asked for again while it closes, it turns round.
    fn open_mission(&mut self) {
        if let Some(m) = &mut self.mission {
            return m.reopen();
        }
        if split::is_choosing() || self.beside.is_some() {
            return;
        }
        self.clear_the_screen();
        // A game keeps the display: then it is the overview of Windows.
        let may = full::may_be_left(self.display().id);
        let open = |d: &mut Desk| {
            let (at, over, free) = (d.display(), full::stage_on(d.display().id), d.free());
            mission::Overview::open(&mut d.overviews, &d.snapshot, (&at).into(), over, free, d.dock_layer.hwnd, &d.backdrop, &mut d.text).ok()
        };
        self.mission = if may { open(self) } else { None };
        if self.mission.is_none() {
            return actions::press_later(actions::TASK_VIEW);
        }
        self.displays.mission = self.displays.here();
        self.with_bar(self.displays.mission, |d| d.bar_layer.raise());
    }

    /// Puts everything back, with a window that was chosen in front.
    fn close_mission(&mut self, chosen: Option<isize>) {
        if let Some(m) = &mut self.mission {
            m.close(chosen);
        }
    }

    /// For the key. A game keeps the screen for itself.
    fn toggle_mission(&mut self) {
        if self.mission.as_ref().is_some_and(|m| !m.closing()) {
            self.close_mission(None);
        } else if full::may_be_left(self.display().id) {
            self.open_mission();
        }
    }

    /// To the desktop next to this one, or to what fills the display.
    fn go_beside(&mut self, right: bool) {
        let d = self.display();
        if self.mission.is_some() || self.beside.is_some() || split::is_choosing() || !full::may_be_left(d.id) {
            return;
        }
        self.clear_the_screen();
        self.beside = mission::Walk::new(&mut self.overviews, (&d).into(), full::stage_on(d.id), self.dock_layer.hwnd, self.snapshot.looks.clone(), right);
    }

    fn on_mission(&mut self, input: Input, at: (f32, f32)) {
        // With a menu open a click next to it only closes that.
        let free = self.menu.is_none() && self.center.is_none();
        let Some(m) = &mut self.mission else { return };
        match input {
            Input::LeftDown if free => m.press(at),
            Input::LeftUp => m.release(&mut self.overviews, at, &mut self.text),
            _ => {}
        }
    }

    /// Moves the overview on. Returns whether there is one.
    fn run_mission(&mut self, at: (f32, f32), dt: f32) -> bool {
        let (x, y) = cursor();
        let free = self.menu.is_none() && self.center.is_none();
        let over = free && !self.over_own_window(x, y);
        let Some(m) = &mut self.mission else { return false };
        let step = m.frame(&mut self.overviews, over.then_some(at), free, dt, &mut self.text, self.snapshot.dark);
        if let mission::Step::Going = step {
            return true;
        }
        self.mission = None;
        if let mission::Step::Failed = step {
            actions::press(actions::TASK_VIEW);
        }
        true
    }

    fn let_menu_go(&mut self, chosen: bool) {
        if let Some(mut m) = self.menu.take() {
            m.close(chosen);
            self.leaving.push(m);
        }
        self.shelf.end_list();
        if self.bar.open.take().is_some() {
            self.bar_dirty = true;
        }
    }

    /// Follows the pointer while a menu is open. Returns whether one is.
    fn run_menu(&mut self, at: (f32, f32), dt: f32) -> bool {
        let Some(m) = &mut self.menu else { return false };
        let under = m.point(at, &mut self.text);
        m.draw(dt, &mut self.text);
        let inside = m.covers(at);
        if self.drag_from_list(at, under.as_ref()) {
            return true;
        }
        let now = (held(VK_LBUTTON), held(VK_RBUTTON));
        let clicked = tapped() || now.0 && !self.buttons.0 || now.1 && !self.buttons.1;
        // Pressed on a title, dragged away and let go next to the menu: that chooses nothing.
        let let_go = !now.0 && self.buttons.0;
        self.buttons = now;
        let on_bar = self.bar_hit(at);
        if held(VK_ESCAPE) || (clicked || let_go) && !inside && on_bar.is_none() {
            self.close_menu();
        } else if let (Some(open), Some((part, r))) = (self.bar.open, on_bar) {
            // With one menu of the bar open the others follow the pointer.
            if part != open && self.bar.opens(part) {
                self.open_part(part, r.x);
            }
        }
        if self.photo.is_none_or(|p| p.elapsed() > Duration::from_millis(1800)) {
            // The window in front may be minimized from here, and should not have to wait for its photograph then.
            self.photo = Some(Instant::now());
            if let Some(g) = &self.genie {
                g.send(genie::Ask::Hover(self.snapshot.front_window));
            }
        }
        self.run_list();
        true
    }

    fn on_menu(&mut self, at: (f32, f32)) {
        let command = self.menu.as_mut().and_then(|m| m.point(at, &mut self.text));
        if let Some(c) = command {
            self.let_menu_go(true);
            // The context menu fades before the Apps slot starts closing (Dock, "Apps", 19.696–19.931).
            if matches!(c, Command::Close(_) | Command::Dock(place::Set::Apps(false))) {
                self.after = Some(c);
            } else {
                self.execute(c);
            }
        }
    }

    fn execute(&mut self, c: Command) {
        let front = self.snapshot.front_window;
        let finder = worker::finder();
        match c {
            Command::Open(target) => actions::open(target),
            Command::Keys(keys) => actions::press(keys),
            Command::Power(p) => actions::power(p),
            Command::Activate(w) => self.bring(&[w]),
            Command::Tile(id) => self.open_tile(&id),
            Command::ShowInFolder(id) => match &self.finder {
                Some(f) => f.show(id.into()),
                None => actions::show_in_folder(&id),
            },
            Command::Finder(c) => self.finder.iter().for_each(|f| f.run(c.clone())),
            Command::Hide(id) => self.put_away(&self.windows_of(&id)),
            Command::HideOthers => {
                let others = self.snapshot.apps.iter().filter(|a| Some(&a.id) != self.snapshot.front.as_ref());
                let all: Vec<isize> = others.flat_map(|a| a.windows.iter().map(|w| w.hwnd)).collect();
                self.put_away(&all);
            }
            Command::ShowAll => {
                let hidden = self.snapshot.apps.iter().flat_map(|a| &a.windows).filter(|w| w.minimized);
                let all: Vec<isize> = hidden.map(|w| w.hwnd).collect();
                self.bring(&all);
            }
            Command::Close(id) => actions::close(&self.windows_of(&id)),
            Command::Minimize => self.put_away(&[front]),
            Command::Zoom => actions::zoom(front),
            Command::Split(id, side) => {
                if self.settings.split_view && id != 0 && id == front {
                    if let Some(side) = side {
                        if !full::is_stage(id) && !split::is_part(id) && !split::is_choosing() {
                            split::begin(id, side);
                        }
                    } else {
                        split::leave(id);
                    }
                }
            }
            Command::EmptyTrash => self.ask_about_bin(),
            Command::Shelf(path, what) => self.change_shelf(&path, what),
            Command::Thing(path) => self.open_file(&path),
            Command::Autostart(on) => system::set_starts_with_windows(on),
            Command::Pin(id) if id != finder => {
                let name = self.snapshot.looks.get(&id).map_or_else(|| apps::stem(&id), |l| l.name.clone());
                self.pins.push(Pin { target: apps::shell_name(&id), id, name });
                self.save_pins();
            }
            Command::Unpin(id) => {
                self.pins.retain(|p| p.id != id);
                self.save_pins();
            }
            Command::Pin(_) => {}
            Command::Program(what) => self.do_program(what),
            Command::Dock(what) => self.set_dock(what),
            Command::BarSettings => self.open_prefs(),
            Command::Own(row) => self.menus.choose(row),
            Command::CloseBarSettings => self.prefs.close(),
            Command::StageManager => self.toggle_stage(),
            Command::Quit => self.quit = true,
        }
    }

    fn toggle_stage(&mut self) {
        self.stage.toggle();
        self.controls.stage = Some(self.stage.is_on());
    }

    fn save_pins(&mut self) {
        self.prefs.pen.pins(&self.pins);
        let _ = self.ask.send(Ask::Pins(self.pins.clone()));
        self.refresh_tiles();
    }
}

/// The same two placements as the green button, reachable even with window buttons off.
fn split_item(id: isize, full: bool, paired: bool, choosing: bool) -> Option<Item<Command>> {
    use crate::ui::split::Side;
    if id == 0 || choosing {
        return None;
    }
    if paired {
        return Some(Item::new(t("Выйти из Split View", "Exit Split View"), Command::Split(id, None)));
    }
    if full {
        return None;
    }
    Some(Item::dead("Split View").with(vec![
        Item::new(t("Слева на экране", "Left of Screen"), Command::Split(id, Some(Side::Left))),
        Item::new(t("Справа на экране", "Right of Screen"), Command::Split(id, Some(Side::Right))),
    ]))
}

/// Where the settings that have no window of their own are changed.
fn settings_file() -> Command {
    Command::Open(config::folder().join("settings.txt").to_string_lossy().into_owned())
}

/// The page of Windows about what the connection goes through.
fn network_page(via: Via) -> &'static str {
    match via {
        Via::Cable => "ms-settings:network-ethernet",
        Via::Wifi(_) | Via::Idle => "ms-availablenetworks:",
        Via::Nothing => "ms-settings:network-status",
    }
}

/// Writes a canvas to the folder for temporary files.
fn save_picture(c: &Canvas) {
    // The colours of a canvas are already multiplied with how solid they are, those of a file are not.
    let plain = |p: &[u8; 4]| [2, 1, 0].map(|i| (p[i] as u32 * 255 / (p[3] as u32).max(1)).min(255) as u8);
    let px: Vec<u8> = c.px.iter().flat_map(|p| [plain(p).as_slice(), &[p[3]]].concat()).collect();
    if let Some(i) = image::RgbaImage::from_raw(c.w as u32, c.h as u32, px) {
        let _ = i.save(std::env::temp_dir().join("orchard-dock.png"));
    }
}

/// Milliseconds since the last full second: the clock changes with the next one.
fn now_ms() -> u32 {
    (unsafe { GetLocalTime() }).wMilliseconds.min(999) as u32
}
