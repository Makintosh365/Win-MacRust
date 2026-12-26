//! What Orchard remembers, in plain text files in %APPDATA%\Orchard.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, mpsc};

use super::apps::Pin;
use super::keys::{ALT_SPACE, Combo, WIN_F3};
use crate::ui::stack::{Shelf, Sort, View};
use crate::ui::dock::SIZES;
use crate::ui::finder::{Layouts, Tags};
use crate::ui::genie::Effect;
use crate::ui::prefs::Prefs;
use crate::ui::side::Side;

/// Where the three buttons for windows are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buttons {
    /// On every window, over its own.
    Window,
    /// In the menu bar, for the window in front.
    Bar,
    Nowhere,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Side of a Dock icon in points, at rest and under the pointer.
    pub size: f32,
    pub zoom: f32,
    /// Whether they get larger under the pointer at all.
    pub magnify: bool,
    /// The shortcut to the Apps view of Spotlight, next to Finder.
    pub dock_apps: bool,
    /// Separate minimized windows next to the Trash.
    pub dock_windows: bool,
    /// The edge of the display at which the Dock stands, and whether it hides until the pointer comes there.
    pub dock_side: Side,
    pub dock_hide: bool,
    pub hide_taskbar: bool,
    /// A menu bar on every display and the Dock where it is called, or everything on the main one alone.
    pub all_displays: bool,
    /// Whether the glass of the Dock shows the windows behind it.
    pub live_glass: bool,
    /// Folders open in Orchard's own finder and not in the Explorer.
    pub finder: bool,
    /// How windows go into the Dock; `None` leaves it to Windows.
    pub minimize: Option<Effect>,
    /// Windows take up half or a quarter of the display when they are dragged to its edge, and Windows does not dock them.
    pub tiling: bool,
    /// Two windows can share all of a display.
    pub split_view: bool,
    /// The three buttons of a Mac to close, minimize and enlarge windows.
    pub window_buttons: Buttons,
    /// Only the windows of one group are on the display, the others are small stacks at its left edge.
    pub stage_manager: bool,
    /// `None` follows Windows.
    pub russian: Option<bool>,
    /// Opens Spotlight; `None` when no key is to do that.
    pub spotlight_key: Option<Combo>,
    /// The same for Mission Control.
    pub mission_key: Option<Combo>,
    /// To the desktop on the left and on the right. The keys of a Mac belong to every text field in Windows.
    pub desktop_keys: [Option<Combo>; 2],
    /// Spotlight can do things and not only find them.
    pub actions: bool,
    /// Spotlight remembers what was copied, until Orchard ends.
    pub clipboard_history: bool,
    /// Downloads that are on their way are shown under the icon of their folder.
    pub downloads_progress: bool,
    /// The menu bar shows the menus of the program in front, if that has any that can be read.
    pub app_menus: bool,
    /// Alt and Tab show the programs as on a Mac, and not the windows as Windows does.
    pub app_switcher: bool,
    /// Everything about the menu bar, which has a window of its own for that.
    pub bar: Prefs,
    /// Whether the keys for the volume show our sign and not the one of Windows, and how many of their steps lead from
    /// silence to the loudest.
    pub level_sign: bool,
    pub volume_steps: f32,
    /// Keys for the brightness of the main display; most keyboards for desktop computers have none.
    pub brighter_key: Option<Combo>,
    pub darker_key: Option<Combo>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { size: 56.0, zoom: 104.0, magnify: true, dock_apps: true, dock_windows: false, dock_side: Side::Bottom, dock_hide: false, hide_taskbar: true, all_displays: true, live_glass: true, finder: true, minimize: Some(Effect::Genie), tiling: true, split_view: true, window_buttons: Buttons::Window, stage_manager: false, russian: None, spotlight_key: Some(ALT_SPACE), mission_key: Some(WIN_F3), desktop_keys: [None; 2], actions: true, clipboard_history: false, downloads_progress: true, app_menus: true, app_switcher: true, bar: Prefs::default(), level_sign: true, volume_steps: 16.0, brighter_key: None, darker_key: None }
    }
}

const TEMPLATE: &str = "# Orchard. Изменения действуют после перезапуска. / Changes apply after a restart.
# Размер иконок Dock (16-128) и размер под курсором (до 160). / Size of the Dock icons, at rest and under the pointer.
size=56
zoom=104
# Увеличивать иконки под курсором. Это, край экрана, скрытие и размер меняются и прямо в Dock: правой кнопкой на черте
# перед папками, а размер ещё и перетаскиванием этой черты; там всё действует сразу. / Whether icons grow under the
# pointer. This, the edge, hiding and the size can also be changed in the Dock itself, at once: with the right button on
# the line before the folders, and the size by dragging that line.
magnify=yes
# Показывать «Приложения» рядом с Finder. / Show Apps next to Finder. Also available in the divider menu.
dock_apps=yes
# Показывать окна перед Корзиной при сворачивании. / Show minimized windows before the Trash.
dock_windows=no
# Край экрана, у которого стоит Dock: left, bottom или right. / The edge of the screen at which the Dock stands.
dock_side=bottom
# Прятать Dock, пока курсор не подойдёт к его краю. / Hide the Dock until the pointer comes to its edge.
dock_hide=no
# Прятать панель задач Windows, пока Orchard работает. / Hide the Windows taskbar while Orchard runs.
hide_taskbar=yes
# Несколько мониторов. all: строка меню на каждом, Dock приходит туда, где указатель прижали к нижнему краю; main: всё
# только на основном. / Several displays. all: a menu bar on each, and the Dock comes to where the pointer is pushed
# against the lower edge; main: everything on the main one alone.
displays=all
# Показывать в стекле Dock окна за ним; пока окно там, Dock не попадает на снимки экрана. / Show the windows behind the
# Dock in its glass; while one is there the Dock is not on screenshots.
live_glass=yes
# Папки открывает Finder: orchard. Вернуть Проводник: explorer. / Folders open in the Finder: orchard. To have the
# Explorer back: explorer.
finder=orchard
# Как окна сворачиваются в Dock: genie, scale или windows (как в Windows). / How windows go into the Dock: genie, scale
# or windows (as Windows does it).
minimize=genie
# Окно у края экрана занимает половину или четверть, как на Mac; прилипание Windows на это время выключено. / A window at
# an edge takes up half or a quarter of the screen, as on a Mac; meanwhile Windows does not dock windows.
tiling=yes
# Split View: два окна рядом во весь экран, с чёрной полосой между ними (меню под зелёным кружком, «Во весь экран»). /
# Split View: two windows side by side over the whole display with a black bar between them (the menu under the green
# button, «Full Screen»).
split_view=yes
# Три кружка, которые сворачивают, разворачивают и закрывают окно: window (на каждом окне поверх кнопок Windows), bar (в
# строке меню, для окна впереди) или no. / Three buttons to minimize, enlarge and close a window: window (on every window,
# over those of Windows), bar (in the menu bar, for the window in front) or no.
window_buttons=window
# Менеджер сцены: на экране окна одной программы или группы, остальные стоят стопками слева; переключается и в Пункте
# управления, и в меню с буквой M. / Stage Manager: the windows of one group are on the screen, the others wait in stacks at
# the left; Control Center and the M menu switch it too.
stage_manager=no
# Язык: auto, ru или en. / Language: auto, ru or en.
language=auto
# Клавиши для Spotlight, например alt+space, ctrl+shift+k или win+f3; none: без клавиш. / Keys that open Spotlight; none for no key.
spotlight_key=alt+space
# Клавиши для Mission Control. / Keys that open Mission Control.
mission_key=win+f3
# Клавиши к соседнему рабочему столу слева и справа, со сдвигом экрана. На Mac это ctrl+left и ctrl+right, но в Windows ими
# ходят по словам в тексте, и программы их тогда не получат; none: только клавиши Windows (Win+Ctrl+стрелки). / Keys for
# the desktop on the left and on the right, as if the screen moved. On a Mac these are ctrl+left and ctrl+right, but in
# Windows they move by words in a text, and programs would not get them any more; none: only those of Windows
# (Win+Ctrl+arrows).
desktop_left_key=none
desktop_right_key=none
# Действия в Spotlight: письмо, таймер, заметка, звук, оформление и другие, в том числе по двум буквам. / Actions in
# Spotlight: a letter, a timer, a note, the sound, the appearance and more, also by two letters.
spotlight_actions=yes
# Помнить скопированное и показывать в Spotlight (Ctrl+4). Только в памяти и только до выхода из Orchard; пароли, которые
# программы помечают как секретные, не запоминаются. / Remember what was copied and show it in Spotlight (Ctrl+4). Only in
# memory and only until Orchard quits; what programs mark as secret is left out.
clipboard_history=no
# Полоса под папкой «Загрузки» в Dock, пока в нее что-то загружается. / A bar under the folder Downloads in the Dock while
# something is on its way into it.
downloads_progress=yes
# Alt+Tab переключает программы, как на Mac: yes. Оставить переключатель Windows: no. / Alt+Tab switches between programs,
# as on a Mac: yes. To keep the switcher of Windows: no.
app_switcher=yes
# Показывать в строке меню собственные меню программ, у которых они есть. / Show the programs' own menus in the menu bar,
# for those that have any.
app_menus=yes
# Строка меню. Всё ниже меняется и в окне «Настройки строки меню…» (меню с буквой M) и там действует сразу. / The menu
# bar. All below can also be changed in the window «Menu Bar Settings…» (the M menu), at once.
# Когда строка прячется: always, desktop (на рабочем столе), fullscreen (в полном экране), never. / When the bar hides:
# always, desktop, fullscreen or never.
bar_hide=fullscreen
# Фон под строкой: обои без узора. / A ground under the bar: the wallpaper without its pattern.
bar_background=no
# Значки справа. / The signs on the right.
bar_spotlight=yes
bar_network=yes
bar_battery=yes
bar_sound=yes
bar_control_center=yes
# Часы. Дата: always, fits (когда хватает места), never; вид: digital, analog; 24 часа: auto (как принято в языке), yes,
# no. / The clock. Its date: always, fits (as long as there is room), never; its style: digital, analog; 24 hours: auto
# (as is usual in the language), yes, no.
clock_date=fits
clock_weekday=yes
clock_style=digital
clock_24h=auto
clock_ampm=yes
clock_flash=no
clock_seconds=no
# Свой знак громкости под строкой меню вместо окошка Windows, когда нажаты клавиши громкости: yes или no; за сколько нажатий
# проходит вся шкала: 16, как на Mac (у Windows 50). / Our own sign for the volume below the menu bar instead of the one of
# Windows when its keys are pressed: yes or no; how many steps the whole scale has: 16 as on a Mac (Windows has 50).
level_sign=yes
volume_steps=16
# Клавиши яркости основного экрана, например ctrl+f2 и ctrl+f1; none: без клавиш. / Keys for the brightness of the main
# display, such as ctrl+f2 and ctrl+f1; none for no keys.
brighter_key=none
darker_key=none
";

/// How the line about folders began in the template while the Explorer was still the default. `finder=windows` right below
/// it was written by Orchard and not chosen by the user, so it does not count. Everywhere else it does.
const OLD_FINDER: &str = "# Чем открывать папки: windows (Проводник) или orchard (Finder).";

pub fn folder() -> PathBuf {
    // What the user has there is no business of a test.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("orchard-test-{}-home", std::process::id()));
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Orchard")
}

fn number(value: &str) -> Option<f32> {
    value.parse().ok().filter(|v: &f32| v.is_finite())
}

pub fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    let mut before = "";
    for line in text.trim_start_matches('\u{feff}').lines() {
        let above = std::mem::replace(&mut before, line);
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "size" => s.size = number(value).map_or(s.size, |v| v.clamp(SIZES.0, SIZES.1)),
            "zoom" => s.zoom = number(value).map_or(s.zoom, |v| v.clamp(SIZES.0, 160.0)),
            "magnify" => s.magnify = !matches!(value, "no" | "0" | "false" | "нет"),
            "dock_apps" => s.dock_apps = !matches!(value, "no" | "0" | "false" | "нет"),
            "dock_windows" => s.dock_windows = matches!(value, "yes" | "1" | "true" | "да"),
            "dock_side" => s.dock_side = Side::ALL.into_iter().find(|e| e.word() == value).unwrap_or(s.dock_side),
            "dock_hide" => s.dock_hide = matches!(value, "yes" | "1" | "true" | "да"),
            "hide_taskbar" => s.hide_taskbar = !matches!(value, "no" | "0" | "false" | "нет"),
            "displays" => s.all_displays = !matches!(value, "main" | "one" | "1" | "no" | "нет"),
            "live_glass" => s.live_glass = !matches!(value, "no" | "0" | "false" | "нет"),
            "finder" => s.finder = !matches!(value, "explorer" | "no" | "0" | "false" | "нет") && (value != "windows" || above.starts_with(OLD_FINDER)),
            "minimize" => s.minimize = [("genie", Some(Effect::Genie)), ("scale", Some(Effect::Scale)), ("windows", None)].iter().find(|m| m.0 == value).map_or(s.minimize, |m| m.1),
            "tiling" => s.tiling = !matches!(value, "no" | "0" | "false" | "нет"),
            "split_view" => s.split_view = !matches!(value, "no" | "0" | "false" | "нет"),
            "window_buttons" => {
                s.window_buttons = match value {
                    "no" | "0" | "false" | "нет" => Buttons::Nowhere,
                    "bar" => Buttons::Bar,
                    _ => Buttons::Window,
                }
            }
            "stage_manager" => s.stage_manager = matches!(value, "yes" | "1" | "true" | "да"),
            "language" => s.russian = [("ru", true), ("en", false)].iter().find(|l| l.0 == value).map(|l| l.1),
            "spotlight_key" if value.eq_ignore_ascii_case("none") => s.spotlight_key = None,
            "spotlight_key" => s.spotlight_key = Combo::parse(value).or(s.spotlight_key),
            "mission_key" if value.eq_ignore_ascii_case("none") => s.mission_key = None,
            "mission_key" => s.mission_key = Combo::parse(value).or(s.mission_key),
            "level_sign" => s.level_sign = !matches!(value, "no" | "0" | "false" | "нет"),
            "volume_steps" => s.volume_steps = number(value).map_or(s.volume_steps, |v| v.clamp(4.0, 100.0)),
            "brighter_key" => s.brighter_key = Combo::parse(value),
            "darker_key" => s.darker_key = Combo::parse(value),
            "spotlight_actions" => s.actions = !matches!(value, "no" | "0" | "false" | "нет"),
            // Only a clear yes turns this on.
            "clipboard_history" => s.clipboard_history = matches!(value, "yes" | "1" | "true" | "да"),
            "downloads_progress" => s.downloads_progress = !matches!(value, "no" | "0" | "false" | "нет"),
            "app_menus" => s.app_menus = !matches!(value, "no" | "0" | "false" | "нет"),
            "app_switcher" => s.app_switcher = !matches!(value, "no" | "0" | "false" | "нет"),
            "desktop_left_key" | "desktop_right_key" => s.desktop_keys[usize::from(key.trim() == "desktop_right_key")] = Combo::parse(value),
            other => s.bar.take(other, value),
        }
    }
    s
}

/// Only the desktop creates the settings template. A locked profile is different
/// from an absent one: the owner may have opted out of any of the shell changes.
pub fn settings() -> Option<Settings> {
    settings_at(&folder().join("settings.txt"), true)
}

pub fn finder_language() -> Option<bool> {
    settings_at(&folder().join("settings.txt"), false)?.russian
}

fn settings_at(file: &Path, initialize: bool) -> Option<Settings> {
    match kept(file) {
        Kept::Text(text) => Some(parse(&text)),
        Kept::Nothing if !initialize => Some(Settings::default()),
        Kept::Nothing => {
            let _ = std::fs::create_dir_all(file.with_file_name("icons"));
            use std::os::windows::fs::OpenOptionsExt;
            match std::fs::OpenOptions::new().create_new(true).write(true).share_mode(0).open(file) {
                Ok(mut first) => {
                    first.write_all(TEMPLATE.as_bytes()).ok()?;
                    Some(Settings::default())
                }
                // A concurrent first launch may have written the file.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => settings_at(file, false),
                Err(_) => None,
            }
        }
        Kept::Closed => None,
    }
}

/// The same file with another value for one key. Everything else in it stays as it is, to the byte: the user writes in
/// it too. A key that is not there yet comes at the end.
fn with_value(file: &[u8], key: &str, value: &str) -> Vec<u8> {
    let mut at = 0;
    let mut place = None;
    for line in file.split_inclusive(|b| *b == b'\n') {
        let start = if at == 0 && line.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
        if let Some(eq) = line.iter().position(|b| *b == b'=').filter(|eq| *eq >= start && line[start..*eq].trim_ascii() == key.as_bytes()) {
            let old = &line[eq + 1..];
            let before = old.iter().take_while(|b| matches!(b, b' ' | b'\t')).count();
            let old = old[before..].trim_ascii_end();
            // The last one counts, as when it is read.
            place = Some((at + eq + 1 + before, old.len()));
        }
        at += line.len();
    }
    if let Some((from, len)) = place {
        return [&file[..from], value.as_bytes(), &file[from + len..]].concat();
    }
    let end: &[u8] = if file.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let gap = if file.is_empty() || file.ends_with(b"\n") { &[][..] } else { end };
    [file, gap, format!("{key}={value}").as_bytes(), end].concat()
}

/// One writer keeps changes in order without waiting for a slow or temporarily locked profile on the UI thread.
enum Change {
    Settings(Vec<(&'static str, String)>),
    Pins(Vec<Pin>),
    Shelves(Vec<Shelf>),
    Tiles(String),
    Finder(String),
    Opened(Profile),
    Favorites(Vec<PathBuf>),
    Tags(Arc<Tags>),
    Layouts(Arc<Layouts>),
}

/// The Finder runs on its own message loop. It can enqueue writes without holding the
/// profile writer open when the desktop shuts down first.
#[derive(Default)]
pub struct FinderWriter(Weak<mpsc::Sender<Change>>);

fn parse_favorites(text: &str) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    text.trim_start_matches('\u{feff}').lines().map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.file_name().is_some() && !p.as_os_str().to_string_lossy().contains('\0'))
        .filter(|p| seen.insert(p.as_os_str().to_ascii_lowercase())).collect()
}

pub fn favorites() -> Vec<PathBuf> {
    match kept(&folder().join("favorites.txt")) {
        Kept::Text(s) => parse_favorites(&s),
        _ => Vec::new(),
    }
}

pub fn tags() -> Arc<Tags> {
    match kept(&folder().join("tags.txt")) {
        Kept::Text(s) => Arc::new(Tags::parse(&s)),
        _ => Arc::default(),
    }
}

pub fn layouts() -> Arc<Layouts> {
    match kept(&folder().join("layouts.txt")) {
        Kept::Text(s) => Arc::new(Layouts::parse(&s)),
        _ => Arc::default(),
    }
}

/// The snapshot actually seen by this process, which can differ from the
/// profile on disk after a change made in a separately started Finder.
#[derive(Default)]
struct Profile {
    favorites: Vec<PathBuf>,
    tags: Arc<Tags>,
    layouts: Arc<Layouts>,
}

trait SharedList: Default + PartialEq {
    fn decode(text: &str) -> Self;
    fn encode(&self) -> String;
    fn merge(&mut self, old: &Self, new: &Self);
}

impl SharedList for Arc<Tags> {
    fn decode(text: &str) -> Self { Arc::new(Tags::parse(text)) }
    fn encode(&self) -> String { self.text() }
    fn merge(&mut self, old: &Self, new: &Self) { Arc::make_mut(self).merge_edits(old, new); }
}

impl SharedList for Arc<Layouts> {
    fn decode(text: &str) -> Self { Arc::new(Layouts::parse(text)) }
    fn encode(&self) -> String { self.text() }
    fn merge(&mut self, old: &Self, new: &Self) { Arc::make_mut(self).merge_edits(old, new); }
}

impl SharedList for Vec<PathBuf> {
    fn decode(text: &str) -> Self { parse_favorites(text) }
    fn encode(&self) -> String { self.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\r\n") }

    fn merge(&mut self, old: &Self, new: &Self) {
        use std::collections::HashSet;
        let old: HashSet<_> = old.iter().collect();
        let now: HashSet<_> = new.iter().collect();
        self.retain(|p| !old.contains(p) || now.contains(p));
        let mut seen: HashSet<_> = self.iter().map(|p| p.as_os_str().to_ascii_lowercase()).collect();
        self.extend(new.iter().filter(|p| !old.contains(*p) && seen.insert(p.as_os_str().to_ascii_lowercase())).cloned());
    }
}

/// Read the latest version only on a change and off the UI thread. On failure,
/// the next change still includes the edits we could not save this time.
fn update_list<T: SharedList>(file: &Path, old: &mut T, new: Option<T>) {
    let Some(new) = new else { return };
    let mut live = match kept(file) {
        Kept::Closed => return,
        Kept::Text(s) => T::decode(&s),
        Kept::Nothing => T::default(),
    };
    let text = if live == *old {
        new.encode()
    } else {
        live.merge(old, &new);
        live.encode()
    };
    if replace(file, text.as_bytes()).is_ok() { *old = new; }
}

impl FinderWriter {
    pub fn opened(&self, favorites: &[PathBuf], tags: &Arc<Tags>, layouts: &Arc<Layouts>) {
        if let Some(tx) = self.0.upgrade() {
            let _ = tx.send(Change::Opened(Profile { favorites: favorites.to_vec(), tags: tags.clone(), layouts: layouts.clone() }));
        }
    }

    pub fn layouts(&self, layouts: &Arc<Layouts>) {
        if let Some(tx) = self.0.upgrade() {
            let _ = tx.send(Change::Layouts(layouts.clone()));
        }
    }

    pub fn tags(&self, tags: &Arc<Tags>) {
        if let Some(tx) = self.0.upgrade() {
            let _ = tx.send(Change::Tags(tags.clone()));
        }
    }

    pub fn favorites(&self, paths: &[PathBuf]) {
        if let Some(tx) = self.0.upgrade() {
            let _ = tx.send(Change::Favorites(paths.to_vec()));
        }
    }

    pub fn write(&self, text: String) {
        if let Some(tx) = self.0.upgrade() {
            let _ = tx.send(Change::Finder(text));
        }
    }
}

pub struct Pen {
    lines: Option<Arc<mpsc::Sender<Change>>>,
    work: Option<std::thread::JoinHandle<()>>,
}

type Line = (&'static str, &'static str);

/// Profile files may be briefly in use by an editor or sync client. Never turn a failed read into default contents.
pub(super) fn retry<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for delay in [20, 40, 80, 160] {
        match op() {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => std::thread::sleep(std::time::Duration::from_millis(delay)),
            result => return result,
        }
    }
    op()
}

/// Write beside the destination, never truncating the user's last good copy on a failed or partial write.
pub(super) fn replace(file: &Path, data: &[u8]) -> io::Result<()> {
    static SERIAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let (temp, mut out) = temporary(file, || SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed))?;
    let result = out.write_all(data);
    drop(out);
    let result = result.and_then(|_| retry(|| std::fs::rename(&temp, file)));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

/// An interrupted write may have left a file with the same process ID.
fn temporary(file: &Path, mut serial: impl FnMut() -> u32) -> io::Result<(PathBuf, std::fs::File)> {
    for _ in 0..32 {
        let temp = file.with_extension(format!("{}-{}.tmp", std::process::id(), serial()));
        match std::fs::File::create_new(&temp) {
            Ok(out) => return Ok((temp, out)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn update_settings(file: &Path, lines: Vec<(&str, String)>) {
    let old = match retry(|| std::fs::read(file)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => TEMPLATE.into(),
        Err(_) => return,
    };
    let new = lines.iter().fold(old.clone(), |f, (key, value)| with_value(&f, key, value));
    if new != old {
        let _ = replace(file, &new);
    }
}

impl Pen {
    pub fn new() -> Pen {
        Pen::for_file(folder().join("settings.txt"))
    }

    pub(super) fn for_file(file: PathBuf) -> Pen {
        let (lines, wanted) = mpsc::channel();
        let work = std::thread::spawn(move || {
            let mut profile = Profile::default();
            while let Ok(first) = wanted.recv() {
                let (mut prefs, mut pins, mut shelves) = (Vec::new(), None, None);
                let (mut tiles, mut finder, mut favorites, mut tags, mut layouts) = (None, None, None, None, None);
                for change in std::iter::once(first).chain(wanted.try_iter()) {
                    match change {
                        Change::Settings(all) => prefs.extend(all),
                        Change::Pins(new) => pins = Some(new),
                        Change::Shelves(new) => shelves = Some(new),
                        Change::Tiles(text) => tiles = Some(text),
                        Change::Finder(text) => finder = Some(text),
                        Change::Opened(initial) => profile = initial,
                        Change::Favorites(items) => favorites = Some(items),
                        Change::Tags(t) => tags = Some(t),
                        Change::Layouts(l) => layouts = Some(l),
                    }
                }
                if !prefs.is_empty() {
                    update_settings(&file, prefs);
                }
                if let Some(all) = pins {
                    let _ = replace(&file.with_file_name("dock.txt"), pins_text(&all).as_bytes());
                }
                if let Some(all) = shelves {
                    let _ = replace(&file.with_file_name("folders.txt"), shelves_text(&all).as_bytes());
                }
                if (tags.is_some() || layouts.is_some() || favorites.is_some())
                    && let Some(_turn) = super::shell::Turn::profile()
                {
                    update_list(&file.with_file_name("tags.txt"), &mut profile.tags, tags);
                    update_list(&file.with_file_name("layouts.txt"), &mut profile.layouts, layouts);
                    update_list(&file.with_file_name("favorites.txt"), &mut profile.favorites, favorites);
                }
                for (name, change) in [("tiles.txt", tiles), ("finder.txt", finder)] {
                    if let Some(text) = change {
                        let _ = replace(&file.with_file_name(name), text.as_bytes());
                    }
                }
            }
        });
        Pen { lines: Some(Arc::new(lines)), work: Some(work) }
    }

    fn send(&self, change: Change) {
        if let Some(tx) = &self.lines {
            let _ = tx.send(change);
        }
    }

    pub fn write(&self, lines: Vec<Line>) {
        if !lines.is_empty() {
            self.send(Change::Settings(lines.into_iter().map(|(key, value)| (key, value.to_string())).collect()));
        }
    }

    pub fn finder(&self) -> FinderWriter {
        FinderWriter(self.lines.as_ref().map(Arc::downgrade).unwrap_or_default())
    }

    pub fn tiles(&self, text: String) {
        self.send(Change::Tiles(text));
    }

    pub fn pins(&self, pins: &[Pin]) {
        self.send(Change::Pins(pins.to_vec()));
    }

    pub fn shelves(&self, shelves: &[Shelf]) {
        self.send(Change::Shelves(shelves.to_vec()));
    }

    /// The same for a length, with one digit behind the point at most.
    pub fn write_length(&self, key: &'static str, value: f32) {
        self.send(Change::Settings(vec![(key, ((value * 10.0).round() / 10.0).to_string())]));
    }
}

impl Drop for Pen {
    /// What was chosen last is still written.
    fn drop(&mut self) {
        self.lines = None;
        if let Some(w) = self.work.take() {
            let _ = w.join();
        }
    }
}

pub fn parse_pins(text: &str) -> Vec<Pin> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| {
            let mut part = l.split('\t').map(|p| p.trim().to_string());
            Some(Pin { id: part.next().filter(|p| !p.is_empty())?, name: part.next()?, target: part.next()? })
        })
        .collect()
}

/// What a file of ours holds.
#[derive(Debug, PartialEq)]
enum Kept {
    /// It has not been written yet.
    Nothing,
    Text(String),
    /// It is there, but cannot be read now: what the user has arranged is in it.
    Closed,
}

fn kept(file: &Path) -> Kept {
    match retry(|| std::fs::read(file)) {
        Ok(bytes) => Kept::Text(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Kept::Nothing,
        Err(_) => Kept::Closed,
    }
}

/// The programs kept in the Dock. Before the first change, `first` says which they are, and that is written down.
pub fn pins(first: impl FnOnce() -> Vec<Pin>) -> Vec<Pin> {
    match kept(&folder().join("dock.txt")) {
        Kept::Text(t) => parse_pins(&t),
        Kept::Nothing => {
            let pins = first();
            save_pins(&pins);
            pins
        }
        Kept::Closed => first(),
    }
}

/// At startup, before there is a UI or a settings thread.
pub fn save_pins(pins: &[Pin]) {
    let _ = replace(&folder().join("dock.txt"), pins_text(pins).as_bytes());
}

fn pins_text(pins: &[Pin]) -> String {
    pins.iter().map(|p| format!("{}\t{}\t{}\r\n", p.id, p.name.replace(['\t', '\n', '\r'], " "), p.target)).collect()
}

fn parse_shelves(text: &str) -> Vec<Shelf> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| {
            let part: Vec<&str> = l.split('\t').map(str::trim).collect();
            let word = |i: usize| part.get(i).copied().unwrap_or_default();
            let path = PathBuf::from(part.first().filter(|p| !p.is_empty())?);
            let view = View::ALL.into_iter().find(|v| v.word() == word(1)).unwrap_or(View::Auto);
            let sort = Sort::ALL.into_iter().find(|s| s.word() == word(2)).unwrap_or(Sort::Name);
            Some(Shelf { path, view, sort, pile: word(3) != "folder" })
        })
        .collect()
}

/// The folders and files next to the bin; `None` before the first change.
pub fn shelves() -> Option<Vec<Shelf>> {
    if let Kept::Text(t) = kept(&folder().join("folders.txt")) { Some(parse_shelves(&t)) } else { None }
}

fn shelves_text(all: &[Shelf]) -> String {
    let line = |s: &Shelf| format!("{}\t{}\t{}\t{}\r\n", s.path.display(), s.view.word(), s.sort.word(), if s.pile { "pile" } else { "folder" });
    all.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_read_as_they_were_written() {
        let all = parse_shelves("C:\\Папка\tgrid\tadded\tfolder\r\n\r\nD:\\x\n");
        assert_eq!(all, [Shelf { path: "C:\\Папка".into(), view: View::Grid, sort: Sort::Added, pile: false }, Shelf::new("D:\\x".into())]);
    }

    #[test]
    fn the_template_says_what_is_the_default() {
        assert_eq!(parse(TEMPLATE), Settings::default());
    }

    #[test]
    fn nonsense_in_the_settings_is_harmless() {
        assert_eq!(parse("volume_steps=NaN").volume_steps, 16.0);
        assert!(!parse("").dock_windows && parse("dock_windows=yes").dock_windows);
        assert!(parse("").dock_apps && !parse("dock_apps=no").dock_apps);
        let s = parse("size=huge\nzoom=9999\nhide_taskbar=no\nminimize=magic\n=\nsize");
        assert_eq!(s, Settings { size: 56.0, zoom: 160.0, hide_taskbar: false, ..Settings::default() });
    }

    #[test]
    fn a_new_value_changes_nothing_else() {
        let user = "\u{feff}# Мой файл\r\nsize = 48  \r\n\r\n# size=1\r\nbar_hide=never\r\nкто-то=что-то\r\nSize=5";
        let put = |key, value| String::from_utf8(with_value(user.as_bytes(), key, value)).unwrap();
        assert_eq!(put("size", "56"), user.replace("48", "56"));
        assert_eq!(put("bar_hide", "always"), user.replace("never", "always"));
        assert_eq!(put("clock_flash", "yes"), format!("{user}\r\nclock_flash=yes\r\n"));
        // The first line, one without a value, one that is there twice, and a file without an end of its last line.
        let put = |file: &[u8], key, value| with_value(file, key, value);
        assert_eq!(put("\u{feff}a=1\nb=2".as_bytes(), "a", "7"), "\u{feff}a=7\nb=2".as_bytes());
        assert_eq!(put(b"a=\r\nb=2\r\n", "a", "7"), b"a=7\r\nb=2\r\n");
        assert_eq!(put(b"a=1\na=2\n", "a", "7"), b"a=1\na=7\n");
        assert_eq!(put(b"", "a", "7"), b"a=7\n");
        // Bytes that are no text at all are not ours to repair.
        assert_eq!(put(b"\xff\xfe=\x80\nb=2\n", "b", "3"), b"\xff\xfe=\x80\nb=3\n");
    }

    #[test]
    fn what_was_chosen_reaches_the_file_before_orchard_ends() {
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-settings", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.txt");
        std::fs::write(&file, "size=40\nbar_background=no\n").unwrap();
        let pen = Pen::for_file(file.clone());
        pen.write(vec![("bar_background", "yes")]);
        pen.write(vec![("bar_background", "no"), ("clock_seconds", "yes")]);
        drop(pen);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, "size=40\nbar_background=no\nclock_seconds=yes\n");
        assert!(parse(&text).bar.clock.seconds && parse(&text).size == 40.0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_brief_lock_does_not_discard_changes_or_erase_other_settings() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-busy", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.txt");
        std::fs::write(&file, "# custom\nsize=47\n").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let pen = Pen::for_file(file.clone());
        pen.write(vec![("dock_apps", "no")]);
        let pins = parse_pins("a\tA\ta.exe\nb\tB\tb.exe");
        pen.pins(&pins);
        pen.pins(&pins[1..]);
        let shelves = parse_shelves("C:\\notes\tgrid");
        pen.shelves(&shelves);
        std::thread::sleep(std::time::Duration::from_millis(60));
        drop(held);
        drop(pen);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# custom\nsize=47\ndock_apps=no\n");
        assert_eq!(parse_pins(&std::fs::read_to_string(folder.join("dock.txt")).unwrap()), pins[1..]);
        assert_eq!(parse_shelves(&std::fs::read_to_string(folder.join("folders.txt")).unwrap()), shelves);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sparse_layouts_survive_renames_and_invalid_coordinates_do_not_reach_the_renderer() {
        let dir = std::env::temp_dir().join(format!("orchard-test-{}-layouts", std::process::id()));
        let folder = dir.join("Альбом");
        let text = format!("folder\t7\t{}\n1.25\t3.5\t71\tЗакат.png\n", folder.display());
        let mut data = Arc::new(Layouts::parse(&format!("\u{feff}{text}NaN\t2\t0\tbad\n3\t-4\t0\tbad\n1\t1\t0\t../bad\nfolder\t0\tr\n8\t8\t0\tbad\n")));
        assert_eq!(text, data.text());
        let old = data.clone();
        assert!(Layouts::follow(&mut data, &[(folder.join("Закат.png"), folder.join("Вечер.png"))]));
        assert!(Layouts::follow(&mut data, &[(folder.clone(), dir.join("Планы"))]));
        assert!(data.text().contains("Вечер.png") && data.text().contains("Планы"));
        assert_eq!(text, old.text());
        let pen = Pen::for_file(dir.join("settings.txt"));
        pen.finder().layouts(&data);
        drop(pen);
        let bytes = std::fs::read_to_string(dir.join("layouts.txt")).unwrap();
        assert_eq!(Layouts::parse(&bytes), *data);
        assert!(!folder.exists() && !dir.join("Планы").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tags_survive_a_restart_without_opening_the_files_they_refer_to() {
        let dir = std::env::temp_dir().join(format!("orchard-test-{}-tags", std::process::id()));
        let path = dir.join("Планы и отчёты.md");
        let text = format!("\u{feff}5\t351\t{}\n300\t33\tC:\\bad\n0\t32\tC:\\bad\n23\t33\trelative\n5\tNaN\tC:\\bad", path.display());
        let marks = Arc::new(Tags::parse(&text));
        assert_eq!(marks.text(), format!("5\t351\t{}\n", path.display()));
        let pen = Pen::for_file(dir.join("settings.txt"));
        pen.finder().tags(&marks);
        drop(pen);
        let bytes = std::fs::read_to_string(dir.join("tags.txt")).unwrap();
        assert_eq!(Tags::parse(&bytes), *marks);
        assert!(!path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn favorite_folders_keep_their_order_and_do_not_create_directories() {
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-favorites", std::process::id()));
        let pen = Pen::for_file(folder.join("settings.txt"));
        let paths = vec![folder.join("Личные файлы"), folder.join("Материалы")];
        pen.finder().favorites(&paths);
        drop(pen);
        let text = std::fs::read_to_string(folder.join("favorites.txt")).unwrap();
        assert_eq!(parse_favorites(&format!("\u{feff}{text}\n..\\other\n{text}")), paths);
        assert!(paths.iter().all(|p| !p.exists()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn separate_writers_keep_both_colours_favorites_and_icon_positions() {
        let dir = std::env::temp_dir().join(format!("orchard-test-{}-shared-profile", std::process::id()));
        let folder = dir.join("Общие");
        let p = folder.join("Отчёт.txt");
        let a = Pen::for_file(dir.join("settings.txt"));
        let b = Pen::for_file(dir.join("settings.txt"));
        let updates = |pen: &Pen, bit: u8, name: &str| {
            let writer = pen.finder();
            writer.opened(&[], &Arc::default(), &Arc::default());
            writer.tags(&Arc::new(Tags::parse(&format!("{bit}\t37\t{}\n", p.display()))));
            writer.favorites(&[dir.join(name)]);
            writer.layouts(&Arc::new(Layouts::parse(&format!("folder\t5\t{}\n1\t2\t17\t{name}.txt\n", folder.display()))));
        };
        updates(&a, 1, "Один");
        updates(&b, 4, "Два");
        drop(a);
        drop(b);
        let read = |name| std::fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(read("tags.txt"), format!("5\t37\t{}\n", p.display()));
        let folders = parse_favorites(&read("favorites.txt"));
        assert!(folders.len() == 2 && folders.contains(&dir.join("Один")) && folders.contains(&dir.join("Два")));
        let text = read("layouts.txt");
        assert!(text.contains("Один.txt") && text.contains("Два.txt") && text.lines().count() == 3);
        assert!(!folder.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn removing_one_sessions_entries_keeps_later_edits_and_replacement_files() {
        let dir = std::env::temp_dir().join(format!("orchard-test-{}-shared-delete", std::process::id()));
        let file = dir.join("tags.txt");
        let a = dir.join("a");
        let b = dir.join("b");
        let c = dir.join("c");
        let mut old = Arc::new(Tags::parse(&format!("1\t23\t{}\n2\t45\t{}\n", a.display(), b.display())));
        let latest = format!("5\t23\t{}\n2\t67\t{}\n8\t51\t{}\n", a.display(), b.display(), c.display());
        replace(&file, latest.as_bytes()).unwrap();
        update_list(&file, &mut old, Some(Arc::default()));
        let edited = std::fs::read_to_string(&file).unwrap();
        assert_eq!(edited, latest.replacen("5\t23", "4\t23", 1));
        assert_eq!(old, Arc::default());
        let mut fav = vec![a.clone(), b.clone()];
        fav.merge(&vec![a.clone()], &vec![c.clone()]);
        assert_eq!(fav, [b, c]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_writer_uses_its_known_base_and_retries_edits_after_a_failed_read() {
        let dir = std::env::temp_dir().join(format!("orchard-test-{}-shared-base", std::process::id()));
        let file = dir.join("favorites.txt");
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        replace(&file, vec![a.clone(), b.clone()].encode().as_bytes()).unwrap();
        let mut old = vec![a.clone()];
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&file).unwrap();
        update_list(&file, &mut old, Some(vec![]));
        assert_eq!(old, [a]);
        drop(held);
        let pen = Pen::for_file(dir.join("settings.txt"));
        let writer = pen.finder();
        writer.opened(&old, &Arc::default(), &Arc::default());
        writer.favorites(std::slice::from_ref(&c));
        drop(pen);
        let live = parse_favorites(&std::fs::read_to_string(&file).unwrap());
        assert_eq!(live, [b, c]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closing_finder_and_the_desktop_in_either_order_flushes_the_latest_preferences() {
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-views", std::process::id()));
        let pen = Pen::for_file(folder.join("settings.txt"));
        let finder = pen.finder();
        finder.write("view=columns".to_owned());
        pen.tiles("old".to_owned());
        finder.write("view=gallery".to_owned());
        pen.tiles("new".to_owned());
        drop(pen);
        finder.write("too late".to_owned());
        assert_eq!(std::fs::read_to_string(folder.join("finder.txt")).unwrap(), "view=gallery");
        assert_eq!(std::fs::read_to_string(folder.join("tiles.txt")).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_dock_can_be_anywhere_and_of_any_size() {
        let s = parse("dock_side=left\ndock_hide=yes\nmagnify=no\nsize=38.5\n");
        assert_eq!((s.dock_side, s.dock_hide, s.magnify, s.size), (Side::Left, true, false, 38.5));
        let s = parse("dock_side=top\ndock_hide=maybe\nsize=3\nzoom=NaN\nsize=inf");
        assert_eq!((s.dock_side, s.dock_hide, s.magnify, s.size, s.zoom), (Side::Bottom, false, true, 16.0, 104.0));
        // As it is written after the line was pulled.
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-size", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.txt");
        std::fs::write(&file, "# мой\r\nsize=40\r\nzoom=90\r\n").unwrap();
        let pen = Pen::for_file(file.clone());
        pen.write_length("size", 47.26);
        pen.write(vec![("dock_side", Side::Right.word())]);
        drop(pen);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# мой\r\nsize=47.3\r\nzoom=90\r\ndock_side=right\r\n");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_menu_bar_is_kept_in_the_same_file() {
        let s = parse("bar_hide=always\nbar_network=no\nclock_24h=no\nbar_hide=sometimes\nclock_style=sundial\n");
        assert!(s.bar.hide == crate::ui::prefs::Hide::Always && !s.bar.signs.network && s.bar.clock.hours24 == Some(false) && !s.bar.clock.analog);
        assert_eq!(parse(TEMPLATE).bar, Prefs::default());
        // Every line of the window has its place in the template.
        for (key, value) in Prefs::default().lines() {
            assert!(TEMPLATE.contains(&format!("\n{key}={value}\n")), "{key}");
        }
    }

    #[test]
    fn the_key_for_spotlight_can_be_another_or_none() {
        let key = |line: &str| parse(line).spotlight_key;
        assert_eq!(key("spotlight_key=none"), None);
        assert_eq!(key("spotlight_key = Ctrl+Space"), Combo::parse("ctrl+space"));
        assert_eq!(key("spotlight_key=nonsense"), Some(ALT_SPACE));
        assert_eq!(parse("desktop_left_key=ctrl+left\ndesktop_right_key = Ctrl+Right").desktop_keys, [Combo::parse("ctrl+left"), Combo::parse("ctrl+right")]);
        assert_eq!(parse("desktop_left_key=none").desktop_keys, [None, None]);
        assert_eq!((parse("mission_key=none").mission_key, parse("mission_key=ctrl+up").mission_key), (None, Combo::parse("ctrl+up")));
    }

    #[test]
    fn the_sign_for_the_volume_can_be_left_to_windows() {
        let s = parse("level_sign=no\nvolume_steps=50\nbrighter_key=ctrl+f2\ndarker_key=none");
        assert_eq!((s.level_sign, s.volume_steps, s.brighter_key, s.darker_key), (false, 50.0, Combo::parse("ctrl+f2"), None));
        assert_eq!((parse("volume_steps=0").volume_steps, parse("volume_steps=many").volume_steps, parse("").level_sign), (4.0, 16.0, true));
    }

    #[test]
    fn folders_open_in_the_finder_unless_the_user_says_otherwise() {
        let finder = |text: &str| parse(text).finder;
        assert!(finder("") && finder("finder=orchard") && !finder("finder=windows") && !finder("finder = explorer"));
        // What the template said by itself before, with either end of line, is nobody's choice; a new word there is.
        let old = "# Чем открывать папки: windows (Проводник) или orchard (Finder). / What opens folders: windows (Explorer) or orchard.\r\nfinder=";
        assert!(finder(&format!("live_glass=yes\r\n{old}windows\r\n")) && !finder(&format!("{old}explorer\r\n")));
        assert!(!finder(&format!("{old}windows\r\nsize=56\r\nfinder=windows")), "written once more below, it is meant");
    }

    #[test]
    fn the_clipboard_is_only_remembered_when_asked_for() {
        let keeps = |text: &str| parse(text).clipboard_history;
        assert!(!keeps("") && !keeps("clipboard_history=") && !keeps("clipboard_history=maybe") && keeps("clipboard_history = yes"));
        assert!(parse("").actions && !parse("spotlight_actions=no").actions && !parse("downloads_progress=no").downloads_progress);
    }

    #[test]
    fn windows_go_into_the_dock_as_asked() {
        assert_eq!(parse("minimize = scale").minimize, Some(Effect::Scale));
        assert_eq!(parse("minimize=windows\r\n").minimize, None);
    }

    #[test]
    fn programs_can_keep_their_menus_and_windows_its_switcher() {
        let s = parse("app_menus=no\napp_switcher = no");
        assert!(!s.app_menus && !s.app_switcher && parse("").app_menus && parse("").app_switcher);
    }

    #[test]
    fn everything_can_stay_on_the_main_display() {
        assert_eq!(["", "displays=all", "displays = main", "displays=1"].map(|s| parse(s).all_displays), [true, true, false, false]);
    }

    #[test]
    fn windows_can_be_left_to_the_docking_of_windows() {
        assert!(parse("").tiling && !parse("tiling=no").tiling && parse("").split_view && !parse("split_view=no").split_view);
        assert_eq!(["", "window_buttons=yes", "window_buttons = bar", "window_buttons=no"].map(|s| parse(s).window_buttons), [Buttons::Window, Buttons::Window, Buttons::Bar, Buttons::Nowhere]);
    }

    #[test]
    fn stage_manager_waits_until_it_is_asked_for() {
        assert!(!parse("").stage_manager && !parse("stage_manager=maybe").stage_manager && parse("stage_manager = yes\r\n").stage_manager);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_taken_for_none() {
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-kept", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("dock.txt");
        assert_eq!(kept(&file), Kept::Nothing);
        // Saved by an editor with a mark in front, and with a letter in another encoding.
        std::fs::write(&file, b"\xef\xbb\xbfc:\\a.exe\tA\tC:\\A.lnk\r\nc:\\b.exe\t\xcf\tC:\\B.lnk\r\n").unwrap();
        let Kept::Text(text) = kept(&file) else { panic!("it is there") };
        assert_eq!(parse_pins(&text).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["c:\\a.exe", "c:\\b.exe"]);
        assert_eq!(parse_shelves("\u{feff}C:\\x\tgrid")[0].path, PathBuf::from("C:\\x"));
        // Another program has it for itself: for a moment, which is waited for, or for longer.
        let lock = || std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&file).unwrap();
        let held = lock();
        let other = std::thread::spawn(move || (std::thread::sleep(std::time::Duration::from_millis(120)), drop(held)));
        assert!(matches!(kept(&file), Kept::Text(_)));
        other.join().unwrap();
        let held = lock();
        assert_eq!(kept(&file), Kept::Closed);
        drop(held);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn desktop_defaults_cannot_override_a_locked_profile_and_finder_reads_the_same_language() {
        let root = std::env::temp_dir().join(format!("orchard-test-{}-startup", std::process::id()));
        let file = root.join("settings.txt");
        assert_eq!(settings_at(&file, false), Some(Settings::default()));
        assert!(!root.exists(), "Finder need not initialize desktop settings");
        assert_eq!(settings_at(&file, true), Some(Settings::default()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), TEMPLATE);
        let text = "\u{feff}language=ru\r\nhide_taskbar=no\r\ntiling=no\r\nfinder=explorer\r\n";
        std::fs::write(&file, text).unwrap();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&file).unwrap();
        assert_eq!(settings_at(&file, true), None);
        drop(held);
        let standalone = settings_at(&file, false).unwrap();
        assert_eq!(standalone.russian, Some(true));
        assert_eq!(settings_at(&file, true), Some(standalone.clone()));
        assert!(!standalone.hide_taskbar && !standalone.tiling && !standalone.finder);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        std::fs::write(&file, "language=en").unwrap();
        assert_eq!(settings_at(&file, false).unwrap().russian, Some(false));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_interrupted_write_cannot_block_the_next_process_or_be_overwritten() {
        let root = std::env::temp_dir().join(format!("orchard-test-{}-interrupted", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("settings.txt");
        let old = file.with_extension(format!("{}-0.tmp", std::process::id()));
        std::fs::write(&old, "unfinished").unwrap();
        let mut serial = 0..;
        let (path, out) = temporary(&file, || serial.next().unwrap()).unwrap();
        drop(out);
        assert_ne!(path, old);
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "unfinished");
        assert!(temporary(&file, || 0).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pins_survive_a_round_trip() {
        let p = parse_pins("c:\\a.exe\tИмя\tC:\\A.lnk\r\n\r\nbroken line\n");
        assert_eq!(p, [Pin { id: "c:\\a.exe".into(), name: "Имя".into(), target: "C:\\A.lnk".into() }]);
    }
}
