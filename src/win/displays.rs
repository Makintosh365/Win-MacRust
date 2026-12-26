//! The displays of this computer and what Orchard has on each of them: a menu bar everywhere, and the Dock where it was
//! called last.
//!
//! `Desk::origin`, `screen`, `k` and `backdrop` belong to the display that is being worked on, and `Desk::on` chooses
//! that: whatever draws or is clicked reads them and need not know how many displays there are. In the same way
//! `Desk::bar` and what goes with it is the bar in hand. Between two pieces of work that is the one in use, on the
//! display with the window in front; the others lie in `Host` meanwhile.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetForegroundWindow, GetShellWindow, GetSystemMetrics, GetWindowLongPtrW, SM_CXSCREEN, SM_CYSCREEN, WS_EX_TOPMOST};
use windows::core::{BOOL, w};

use super::apps::{self, Running};
use super::window::Layer;
use super::worker::{Ask, Snapshot};
use super::{Desk, actions, beat, cursor, full, shell};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::Backdrop;
use crate::ui::bar::{self, Bar, Part};
use crate::ui::displays::{self, Display};
use crate::ui::lights::Lights;
use crate::ui::motion::{Drawer, Ramp};

/// For so long the window of a bar that was clicked may take to come to the front.
const PATIENCE: Duration = Duration::from_millis(500);

// ---- what there is

unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
    // EnumDisplayMonitors calls this only while `list` waits for it: the list outlives the call.
    unsafe { (*(all.0 as *mut Vec<HMONITOR>)).push(m) };
    TRUE
}

fn about(m: HMONITOR) -> Option<Display> {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let r = unsafe { GetMonitorInfoW(m, &mut i) }.as_bool().then_some(i.rcMonitor)?;
    // `GetDpiForSystem` stays what it was when the user signed in, whatever the scale is changed to since.
    let (mut dpi, mut same) = (0, 0);
    if unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut same) }.is_err() {
        dpi = unsafe { GetDpiForSystem() };
    }
    Some(Display { id: m.0 as isize, origin: (r.left, r.top), size: ((r.right - r.left).max(320), (r.bottom - r.top).max(240)), k: (dpi as f32 / 96.0).max(0.5) })
}

/// The displays, the main one first; with `everywhere` off that one alone. There is always one.
pub fn list(everywhere: bool) -> Vec<Display> {
    #[cfg(test)]
    if let Some(all) = tests::MADE_UP.with_borrow(Clone::clone) {
        return all.into_iter().filter(|d| everywhere || d.is_main()).collect();
    }
    let mut all: Vec<HMONITOR> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut all as isize)) };
    let mut all: Vec<Display> = all.into_iter().filter_map(about).collect();
    all.sort_by_key(|d| !d.is_main());
    all.retain(|d| everywhere || d.is_main());
    if all.is_empty() {
        // While displays are changed there can be none for a moment.
        let size = unsafe { (GetSystemMetrics(SM_CXSCREEN).max(320), GetSystemMetrics(SM_CYSCREEN).max(240)) };
        all.push(Display { id: 0, origin: (0, 0), size, k: 1.0 });
    }
    all
}

/// Whether something keeps a part of a display free of maximized windows.
pub fn has_strips(d: &Display) -> bool {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(HMONITOR(d.id as *mut _), &mut i) }.as_bool() && i.rcWork != i.rcMonitor
}

/// Where the part of a display ends that is free for windows, in pixels from its upper edge.
pub fn work_bottom(d: &Display) -> i32 {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(HMONITOR(d.id as *mut _), &mut i) }.as_bool() { i.rcWork.bottom - d.origin.1 } else { d.size.1 }
}

/// What Windows calls the display on which most of a window is.
pub fn display_of(window: isize) -> isize {
    unsafe { MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONEAREST) }.0 as isize
}

/// The window that lies on top on a display, and its program.
#[derive(Clone, Debug, PartialEq)]
pub struct Front {
    pub display: isize,
    pub window: isize,
    pub program: String,
}

/// The display with the window in front, or zero for the desktop, and what lies on top on each of them.
pub fn fronts(front: isize, desktop: bool, programs: &[Running]) -> (isize, Vec<Front>) {
    let known = |w: isize| programs.iter().find(|p| p.windows.iter().any(|o| o.hwnd == w)).map(|p| p.id.clone());
    let on_top = |w: isize| unsafe { GetWindowLongPtrW(HWND(w as *mut _), GWL_EXSTYLE) } & WS_EX_TOPMOST.0 as isize != 0;
    let there = apps::stacked(false).into_iter().filter(|w| !w.minimized).filter_map(|w| Some((on_top(w.hwnd), Front { display: display_of(w.hwnd), window: w.hwnd, program: known(w.hwnd)? })));
    // A small player that always lies on top is not what the user works with there, unless there is nothing else.
    let (above, others): (Vec<_>, Vec<_>) = there.partition(|w| w.0);
    (if desktop { 0 } else { display_of(front) }, highest(others.into_iter().chain(above).map(|w| w.1)))
}

/// The first one on every display.
fn highest(all: impl Iterator<Item = Front>) -> Vec<Front> {
    all.fold(Vec::new(), |mut top, f| {
        if !top.iter().any(|t: &Front| t.display == f.display) {
            top.push(f);
        }
        top
    })
}

// ---- what Orchard has there

/// A menu bar that is not in hand, with all that goes with it.
struct Strip {
    /// Goes before the window that it belongs to.
    edge: Option<shell::Edge>,
    layer: Layer,
    bar: Bar,
    canvas: Canvas,
    drawer: Drawer,
    over: full::Over,
    awake: Ramp,
    dirty: bool,
}

impl Strip {
    fn new(like: &Bar) -> windows::core::Result<Strip> {
        let mut bar = Bar::new(like.width);
        (bar.status, bar.signs, bar.clock, bar.grounded) = (like.status.clone(), like.signs, like.clock, like.grounded);
        (bar.logo, bar.lights) = (like.logo.clone(), like.lights.map(|_| Lights::default()));
        Ok(Strip { edge: None, layer: Layer::new(w!("Orchard Menu Bar"))?, bar, canvas: Canvas::new(1, 1), drawer: drawer(), over: full::Over::default(), awake: Ramp::at(0.0), dirty: true })
    }

    /// Puts it into the hand and takes what was there.
    fn swap(&mut self, d: &mut Desk) {
        use std::mem::swap;
        swap(&mut self.edge, &mut d.bar_edge);
        swap(&mut self.layer, &mut d.bar_layer);
        swap(&mut self.bar, &mut d.bar);
        swap(&mut self.canvas, &mut d.bar_canvas);
        swap(&mut self.drawer, &mut d.bar_drawer);
        swap(&mut self.over, &mut d.over);
        swap(&mut self.awake, &mut d.awake);
        swap(&mut self.dirty, &mut d.bar_dirty);
    }
}

pub fn drawer() -> Drawer {
    Drawer::even(0.15, 0.15)
}

/// Before the wallpaper is known.
pub fn no_wallpaper() -> Backdrop {
    Backdrop::flat([90, 70, 60])
}

struct Shown {
    at: Display,
    /// What lies behind everything there. It is in hand while the display is worked on.
    paper: Backdrop,
    strip: Option<Strip>,
}

/// The displays by their numbers, and which of them everything is on.
pub struct Host {
    all: Vec<Shown>,
    /// The one that is worked on, and the one whose bar is in hand.
    here: usize,
    held: usize,
    /// The bar in use, the Dock, and what was opened last.
    pub bar: usize,
    pub dock: usize,
    pub menu: usize,
    pub spotlight: usize,
    pub mission: usize,
    pub prefs: usize,
    /// Where the Dock goes as soon as it has left its display.
    goes: Option<usize>,
    /// The displays may have changed.
    stale: bool,
    /// The window of a bar that was clicked: it is about to come to the front. Until then this is what the worker saw
    /// last.
    expected: Option<(isize, Instant, Snapshot)>,
}

impl Host {
    /// `all` begins with the display whose bar is in hand.
    pub fn new(all: &[Display]) -> Host {
        let shown = |d: &Display| Shown { at: *d, paper: no_wallpaper(), strip: None };
        Host { all: all.iter().map(shown).collect(), here: 0, held: 0, bar: 0, dock: 0, menu: 0, spotlight: 0, mission: 0, prefs: 0, goes: None, stale: false, expected: None }
    }

    pub fn list(&self) -> Vec<Display> {
        self.all.iter().map(|s| s.at).collect()
    }

    pub fn here(&self) -> usize {
        self.here
    }

    pub fn is_here(&self, i: usize) -> bool {
        self.here == i
    }

    /// Whether the bar in hand is the one in use.
    pub fn is_used(&self) -> bool {
        self.held == self.bar
    }

    pub fn have_changed(&mut self) {
        self.stale = true;
    }

    fn number(&self, id: isize) -> Option<usize> {
        self.all.iter().position(|s| s.at.id == id)
    }

    /// The display the pointer is on.
    pub fn at_pointer(&self) -> usize {
        displays::nearest(&self.list(), cursor())
    }

    /// The largest scale of all: icons that are made for it do everywhere.
    pub fn sharpest(&self) -> f32 {
        self.all.iter().map(|s| s.at.k).fold(0.5, f32::max)
    }

    /// The display of the bar that has this window, unless it is the one in hand.
    pub fn idle_bar(&self, window: isize) -> Option<usize> {
        self.all.iter().position(|s| s.strip.as_ref().is_some_and(|b| b.layer.id() == window))
    }

    /// Takes a wallpaper for a display. Returns which one that is.
    pub fn set_paper(&mut self, id: isize, paper: Backdrop, in_hand: &mut Backdrop) -> Option<usize> {
        let i = self.number(id)?;
        *(if i == self.here { in_hand } else { &mut self.all[i].paper }) = paper;
        Some(i)
    }

    /// The worker looks from time to time, and what it saw may be older than a click. Until the window that was clicked
    /// for is there, or is taken too long, everything else is as if it was there.
    fn wait_for_expected(&mut self, s: &mut Snapshot, last: &Snapshot) {
        let Some((window, since, seen)) = &mut self.expected else { return };
        if s.front_window == *window || since.elapsed() > PATIENCE {
            self.expected = None;
        } else {
            *seen = s.clone();
            (s.front_window, s.front_display, s.front, s.lights) = (*window, last.front_display, last.front.clone(), last.lights);
        }
    }
}

impl Desk {
    /// The display that is worked on.
    pub(super) fn display(&self) -> Display {
        self.displays.all[self.displays.here].at
    }

    /// Its size in points.
    pub(super) fn points(&self) -> (f32, f32) {
        self.display().points()
    }

    /// The pixel of the desktop where something at a place of this display begins.
    pub(super) fn corner(&self, r: Rect) -> (i32, i32) {
        ((r.x * self.k).round() as i32 + self.origin.0, (r.y * self.k).round() as i32 + self.origin.1)
    }

    /// Where the room for what is opened on this display ends, in points: at the Dock, if that is here.
    pub(super) fn floor(&self) -> f32 {
        self.free().3
    }

    /// What the Dock leaves of this display, in points: left, upper, right and lower end.
    pub(super) fn free(&self) -> (f32, f32, f32, f32) {
        let (w, h) = self.points();
        if self.displays.is_here(self.displays.dock) { self.dock.leaves() } else { (0.0, 0.0, w, h) }
    }

    /// What is under a point of this display on the bar in hand, or on the Dock. Both may be on another one.
    pub(super) fn bar_hit(&self, at: (f32, f32)) -> Option<(Part, Rect)> {
        self.bar.hit(at.0, at.1).filter(|_| self.displays.is_here(self.displays.held))
    }

    pub(super) fn dock_key(&self, at: (f32, f32)) -> Option<&str> {
        self.dock.hit(at.0, at.1).filter(|_| self.displays.is_here(self.displays.dock)).map(|h| h.0.key.as_str())
    }

    /// From now on another display is worked on.
    pub(super) fn turn_to(&mut self, i: usize) {
        let h = &mut self.displays;
        if i != h.here && i < h.all.len() {
            let before = std::mem::replace(&mut h.here, i);
            std::mem::swap(&mut self.backdrop, &mut h.all[before].paper);
            std::mem::swap(&mut self.backdrop, &mut h.all[i].paper);
        }
        let d = self.display();
        (self.origin, self.screen, self.k) = (d.origin, d.size, d.k);
    }

    /// Does something on a display.
    pub(super) fn on<T>(&mut self, i: usize, work: impl FnOnce(&mut Desk) -> T) -> T {
        let before = self.displays.here;
        self.turn_to(i);
        let done = work(self);
        self.turn_to(before);
        done
    }

    /// Takes the bar of a display into the hand. `false` when there is none.
    fn hold_bar(&mut self, i: usize) -> bool {
        let held = self.displays.held;
        if i != held {
            let Some(mut s) = self.displays.all.get_mut(i).and_then(|s| s.strip.take()) else { return false };
            s.swap(self);
            (self.displays.all[held].strip, self.displays.held) = (Some(s), i);
        }
        self.turn_to(i);
        true
    }

    /// Does something with one bar and with the display it is on.
    pub(super) fn with_bar(&mut self, i: usize, work: impl FnOnce(&mut Desk)) {
        let before = self.displays.here;
        if self.hold_bar(i) {
            work(self);
        }
        self.hold_bar(self.displays.bar);
        self.turn_to(before);
    }

    /// Does something with every bar.
    pub(super) fn each_bar(&mut self, mut work: impl FnMut(&mut Desk)) {
        for i in 0..self.displays.all.len() {
            self.with_bar(i, &mut work);
        }
    }

    /// The display with this bar is in use from now on.
    fn use_bar(&mut self, i: usize) {
        // The end of what is open on the one before, or still about to open, would be told to this one.
        if i != self.displays.bar && self.bar.open.take().is_some() {
            self.bar_dirty = true;
        }
        // Everything that is not on a display of its own is on that one too.
        if self.hold_bar(i) {
            self.displays.bar = i;
        }
    }

    /// The window of a bar that was clicked may never come. The worker says nothing then, because nothing has changed for
    /// it, and the menus would go on being those of a window that is not in front.
    pub(super) fn give_up_waiting(&mut self) {
        let late = |e: &mut (isize, Instant, Snapshot)| e.1.elapsed() > PATIENCE && unsafe { GetForegroundWindow() }.0 as isize != e.0;
        if let Some((_, _, seen)) = self.displays.expected.take_if(late) {
            if seen.front == self.snapshot.front {
                // Another window of the same program came, such as a question that it asks: a menu is still the right one.
                self.snapshot.front_window = seen.front_window;
            }
            self.take_snapshot(seen);
        }
    }

    /// The bar of a display that is not in use was clicked. As on a Mac that puts it to use, with the window that lies on
    /// top there: that is what the menus are for.
    pub(super) fn wake_bar(&mut self, i: usize) {
        self.close_menu();
        self.use_bar(i);
        let id = self.display().id;
        let front = self.snapshot.fronts.iter().find(|f| f.display == id).cloned();
        let window = front.as_ref().map_or_else(|| unsafe { GetShellWindow() }.0 as isize, |f| f.window);
        if window != self.snapshot.front_window {
            // The windows of a test are only numbers, and Windows might know one of them.
            if !cfg!(test) {
                actions::activate(&[window]);
            }
            // After a second click before the first window has come nothing else has been seen yet.
            let seen = self.displays.expected.take().map_or_else(|| self.snapshot.clone(), |e| e.2);
            self.displays.expected = Some((window, Instant::now(), seen));
            self.snapshot.lights = Lights::default();
        }
        (self.snapshot.front_window, self.snapshot.front_display) = (window, if front.is_some() { id } else { 0 });
        self.snapshot.front = front.map(|f| f.program);
        self.each_bar(Desk::tell_bar);
        let _ = self.ask.send(Ask::Look);
    }

    /// Takes in what the worker has seen, as far as it is about displays: the bar follows the window in front.
    pub(super) fn expect_front(&mut self, s: &mut Snapshot) {
        self.displays.wait_for_expected(s, &self.snapshot);
    }

    pub(super) fn follow_front(&mut self, before: isize) {
        let s = &self.snapshot;
        // The desktop is on all displays at once: there the click has just been where the pointer is.
        let i = match s.front_display {
            0 if s.front_window != before => Some(self.displays.at_pointer()),
            0 => None,
            id => self.displays.number(id),
        };
        if let Some(i) = i.filter(|i| *i != self.displays.bar && self.menu.is_none() && self.center.is_none()) {
            self.use_bar(i);
        }
    }

    /// The window that the bar in hand is for, and its program: the one in front, or the highest one on its display.
    pub(super) fn front_here(&self) -> (isize, Option<&String>) {
        let s = &self.snapshot;
        if self.displays.is_used() {
            return (s.front_window, s.front.as_ref());
        }
        let id = self.display().id;
        s.fronts.iter().find(|f| f.display == id).map_or((0, None), |f| (f.window, Some(&f.program)))
    }

    /// Moves the bar in hand on and draws it if anything changed. Returns whether another frame is needed.
    pub(super) fn run_bar(&mut self, pointer: (i32, i32), dt: f32) -> bool {
        let used = self.displays.is_used();
        let away = self.follow_bar(pointer, dt);
        let mut busy = self.over.is_busy();
        let slid = self.bar_drawer.step(away, dt);
        if used {
            let at = self.point(pointer.0, pointer.1);
            busy |= self.run_lights(at, dt);
        }
        // Over a film it stands on a ground of its own, through which nothing is to be seen.
        self.bar_dirty |= self.awake.step(used || self.bar.strip > 0.0, displays::WAKE, dt);
        if self.bar_drawer.gone() {
            self.bar_layer.hide();
            self.bar_dirty = true;
        } else if self.bar.step(dt) || self.bar_dirty || slid {
            busy = true;
            self.draw_bar();
        }
        self.tell_the_finder();
        busy
    }


    pub(super) fn close_menu_here(&mut self) {
        let h = &self.displays;
        if self.menu.is_some() && h.is_here(h.menu) || self.center.is_some() && h.is_here(h.bar) {
            self.close_menu();
        }
    }

    // ---- the Dock goes to another display

    /// Whether nothing holds the Dock where it is.
    fn may_dock_go(&self) -> bool {
        let of_dock = self.menu.is_some() && self.bar.open.is_none();
        !of_dock && self.pressed.is_none() && !self.walk.is_away() && !self.dock.is_pulled() && !self.dock.carries() && !self.dock.has_guest() && self.spread.is_none() && self.mission.is_none()
    }

    /// Takes the Dock to the display it was called to, once it has left the one it was on. Returns whether it is on its
    /// way out.
    pub(super) fn follow_call(&mut self) -> bool {
        if let Some(i) = full::take_call().and_then(|id| self.displays.number(id)).filter(|_| self.may_dock_go()) {
            self.displays.goes = Some(i).filter(|i| *i != self.displays.dock);
        }
        let Some(i) = self.displays.goes else { return false };
        if !self.dock_drawer.gone() {
            return true;
        }
        self.displays.goes = None;
        self.carry_dock(i);
        self.full.arrive(self.displays.all[i].at.id, self.settings.dock_hide);
        false
    }

    /// Puts the Dock on another display while it is out of sight.
    fn carry_dock(&mut self, i: usize) {
        self.dock_layer.hide();
        // The Explorer first takes the strip on the old display back.
        self.dock_edge.iter().for_each(shell::renew);
        self.put_dock(i);
    }

    /// The Dock stands at another edge from now on, for which it may have to go to another display.
    pub(super) fn turn_dock(&mut self) {
        let (all, side, i) = (self.displays.list(), self.settings.dock_side.into(), self.displays.dock);
        self.follow_dock_settings();
        self.carry_dock(if displays::may_stand(&all, side, i) { i } else { displays::home(&all, side) });
    }

    /// The Dock is on this display from now on.
    pub(super) fn put_dock(&mut self, i: usize) {
        self.displays.dock = i;
        // It can only be called to where it can stand.
        let (all, side) = (self.displays.list(), self.settings.dock_side.into());
        let several = (0..all.len()).filter(|i| displays::may_stand(&all, side, *i)).count() > 1;
        full::set_dock(several.then(|| all[i].id), side);
        self.on(i, |d| {
            d.live = false;
            d.reserve_dock();
            d.refresh_dock_glass();
        });
    }

    // ---- displays come and go

    /// Begins with the displays there are.
    pub(super) fn begin_on_displays(&mut self) {
        self.displays.dock = displays::home(&self.displays.list(), self.settings.dock_side.into());
        self.add_bars(Vec::new());
        self.tell_displays();
    }

    /// Gives every display but the one whose bar is in hand a bar, one of `old` if there is one left.
    fn add_bars(&mut self, mut old: Vec<Strip>) {
        for i in (0..self.displays.all.len()).filter(|i| *i != self.displays.held) {
            self.displays.all[i].strip = old.pop().or_else(|| Strip::new(&self.bar).ok());
        }
        self.each_bar(|d| {
            d.bar.width = d.points().0;
            d.over = full::Over::default();
            d.refresh_bar_glass();
            d.rearrange_bar();
            d.bar.settle();
        });
    }

    fn tell_displays(&mut self) {
        let all = self.displays.list();
        full::set_displays(&all);
        let _ = self.ask.send(Ask::Screens(all));
        self.each_bar(Desk::reserve_bar);
        self.put_dock(self.displays.dock);
    }

    /// Looks whether displays were plugged in, taken away, moved or scaled, after Windows has said that something is new.
    pub(super) fn look_at_displays(&mut self) {
        if !std::mem::take(&mut self.displays.stale) {
            return;
        }
        self.beat = beat::Beat::new();
        let (old, new) = (self.displays.list(), list(self.settings.all_displays));
        if new != old {
            self.close_menu();
            self.leaving.clear();
            (self.spread, self.fading, self.mission, self.beside) = (None, None, None, None);
            self.lights.clear();
            self.spotlight.drop_now();
            self.prefs.drop_now();
            self.switcher.drop_now();
            self.editor.drop_now();
            self.level.drop_now();
            self.renew_notes();
            self.bin.drop_now();
            let mut host = Host::new(&new);
            let side = self.settings.dock_side.into();
            host.dock = displays::again(&new, &old[self.displays.dock]).filter(|i| displays::may_stand(&new, side, *i)).unwrap_or_else(|| displays::home(&new, side));
            // The wallpaper of a display that is as large as before is still the right one.
            self.turn_to(0);
            let first = std::mem::replace(&mut self.backdrop, no_wallpaper());
            self.displays.all[0].paper = first;
            let mut bars = Vec::new();
            for s in std::mem::take(&mut self.displays.all) {
                bars.extend(s.strip);
                if let Some(i) = displays::again(&new, &s.at).filter(|i| (new[*i].size, new[*i].k) == (s.at.size, s.at.k)) {
                    host.all[i].paper = s.paper;
                }
            }
            self.backdrop = std::mem::replace(&mut host.all[0].paper, no_wallpaper());
            self.displays = host;
            self.turn_to(0);
            self.add_bars(bars);
            self.renew_edges();
            self.tell_displays();
            let front = unsafe { GetForegroundWindow() }.0 as isize;
            if let Some(i) = self.displays.number(display_of(front)) {
                self.use_bar(i);
            }
            self.each_bar(Desk::tell_bar);
        }
        let _ = self.ask.send(Ask::Look);
    }

    /// The colours of the bar in hand for the wallpaper of its display.
    pub(super) fn refresh_bar_glass(&mut self) {
        self.bar.light_text = self.backdrop.light_between(0.0, bar::HEIGHT * self.k) < 0.62;
        self.refresh_paper();
        self.bar_dirty = true;
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_RETURN, VK_TAB};
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowRect, GetWindowTextW};

    use super::*;
    use crate::ui::displays::Side;
    use crate::ui::deeds::Task;
    use crate::ui::spotlight::View;
    use crate::ui::t;
    use crate::win::behind::Area;
    use crate::win::window::{self, Event, Input};
    use crate::win::{config, controls, search, shelf, worker};

    thread_local! {
        /// Displays that are there only for this thread.
        pub static MADE_UP: std::cell::RefCell<Option<Vec<Display>>> = const { std::cell::RefCell::new(None) };
        /// Where the pointer is for this thread, once a desk has moved on.
        pub static POINTER: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    }

    pub const MAIN: Display = Display { id: 1, origin: (0, 0), size: (3840, 2160), k: 1.5 };
    pub const NEXT: Display = Display { id: 2, origin: (3840, 0), size: (2560, 1440), k: 1.25 };
    const LEFT: Display = Display { id: 3, origin: (-1920, -300), size: (1920, 1080), k: 1.0 };
    /// Where the pointer disturbs nobody.
    const AWAY: (i32, i32) = (1000, 1000);
    const FRAME: f32 = 1.0 / 144.0;

    /// All of the desk without its threads, on displays that do not exist. Nothing of it is ever shown.
    pub struct Stand {
        pub desk: Desk,
        asked: Receiver<Ask>,
        _others: (Receiver<(u64, controls::Ask)>, Receiver<search::Ask>, Receiver<shelf::Ask>),
    }

    impl Stand {
        pub fn new(all: &[Display], change: impl FnOnce(&mut config::Settings)) -> Stand {
            MADE_UP.set(Some(all.to_vec()));
            window::UNSEEN.set(true);
            window::register();
            let mut s = config::Settings { finder: false, minimize: None, tiling: false, split_view: false, window_buttons: config::Buttons::Nowhere, hide_taskbar: false, live_glass: false, spotlight_key: None, mission_key: None, ..config::Settings::default() };
            change(&mut s);
            let ((ask, asked), (controls, a), (search, b), (shelf, c), (post, news)) = (channel(), channel(), channel(), channel(), channel());
            std::fs::create_dir_all(config::folder()).unwrap();
            config::save_pins(&[]);
            let desk = Desk::with(s, |_, _| worker::Helpers { ask, controls, search, eye: None, shelf, news, post }).unwrap();
            let mut stand = Stand { desk, asked, _others: (a, b, c) };
            stand.see(10, 1, &[(1, 10), (2, 20), (3, 30)]);
            stand.settle(AWAY);
            stand
        }

        /// What the worker would tell: the window in front, its display, and what lies on top on each.
        fn see(&mut self, window: isize, display: isize, tops: &[(isize, isize)]) {
            let fronts = tops.iter().map(|t| front(t.0, t.1)).collect();
            self.desk.take_snapshot(Snapshot { front_window: window, front_display: display, front: Some(format!("{window}.exe")), fronts, ..Snapshot::default() });
        }

        /// Lets everything come to rest and returns how many frames that took.
        pub fn settle(&mut self, p: (i32, i32)) -> usize {
            (0..2000).take_while(|_| self.desk.frame(p, FRAME)).count()
        }

        pub fn plug(&mut self, all: &[Display]) {
            MADE_UP.set(Some(all.to_vec()));
            self.desk.displays.have_changed();
            self.desk.look_at_displays();
        }

        /// The bars from the first display on.
        fn bars(&mut self) -> Vec<Seen> {
            let mut all = Vec::new();
            self.desk.each_bar(|d| all.push(Seen { place: place(&d.bar_layer), strength: d.bar_canvas.px.iter().map(|p| p[3]).max().unwrap(), width: d.bar.width }));
            all
        }

        fn places(&mut self) -> Vec<Area> {
            self.bars().iter().map(|b| b.place).collect()
        }

        /// Clicks on a part of the bar of a display and lets go again.
        pub fn click(&mut self, i: usize, part: Part) {
            let mut place = None;
            self.desk.each_bar(|d| {
                if d.displays.here() == i {
                    place = d.bar.place(part).map(|r| (d.bar_layer.id(), d.corner(Rect::new(r.cx(), r.cy(), 0.0, 0.0))));
                }
            });
            let (window, (x, y)) = place.unwrap();
            for input in [Input::LeftDown, Input::LeftUp] {
                self.desk.handle(Event::Mouse(window, input, x, y));
            }
        }
    }

    struct Seen {
        place: Area,
        /// Of its letters.
        strength: u8,
        /// In points.
        width: f32,
    }

    /// The strip that a window keeps free now.
    fn strip(window: isize) -> Option<Area> {
        shell::finish_errands();
        shell::tests::STRIPS.lock().unwrap().iter().rev().find(|s| s.0 == window).map(|s| s.1)
    }

    fn strip_of_bar(d: &Display) -> Area {
        Side::Top.strip(d, (bar::HEIGHT * d.k).round() as i32)
    }

    unsafe extern "system" fn own(h: HWND, all: LPARAM) -> BOOL {
        // EnumThreadWindows calls this only while `window_called` waits for it.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(h) };
        TRUE
    }

    /// Where the window of this thread with this name is.
    pub fn window_called(name: &str) -> Option<Area> {
        let mut all: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(own), LPARAM(&raw mut all as isize)) };
        let title = |h: HWND| {
            let mut buf = [0u16; 64];
            let n = unsafe { GetWindowTextW(h, &mut buf) };
            String::from_utf16_lossy(&buf[..n as usize])
        };
        let mut r = RECT::default();
        all.into_iter().find(|h| title(*h) == name).filter(|h| unsafe { GetWindowRect(*h, &mut r) }.is_ok())?;
        Some((r.left, r.top, r.right, r.bottom))
    }

    impl Drop for Stand {
        fn drop(&mut self) {
            full::set_dock(None, Side::Bottom);
            full::set_displays(&[]);
            let _ = std::fs::remove_dir_all(config::folder());
        }
    }

    fn place(l: &Layer) -> Area {
        let mut r = RECT::default();
        unsafe { GetWindowRect(l.hwnd, &mut r) }.unwrap();
        (r.left, r.top, r.right, r.bottom)
    }

    pub fn turn() -> std::sync::MutexGuard<'static, ()> {
        full::tests::TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn within(r: Area, d: &Display) -> bool {
        r.0 >= d.origin.0 && r.1 >= d.origin.1 && r.2 <= d.right() && r.3 <= d.bottom()
    }

    #[test]
    fn every_display_has_a_bar_of_its_own() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        let all = s.bars();
        assert_eq!(s.places(), [(0, 0, 3840, 39), (3840, 0, 6400, 33), (-1920, -300, 0, -274)]);
        assert_eq!(all.iter().map(|b| b.width).collect::<Vec<_>>(), [2560.0, 2048.0, 1920.0]);
        let strong = |s: &mut Stand| s.bars().iter().map(|b| b.strength > 200).collect::<Vec<_>>();
        assert_eq!(strong(&mut s), [true, false, false], "only the one in use");
        assert!(all[1].strength < 130);
        let mut names = Vec::new();
        s.desk.each_bar(|d| names.push((strip(d.bar_layer.id()), d.front_here().0)));
        assert_eq!(names, [(Some(strip_of_bar(&MAIN)), 10), (Some(strip_of_bar(&NEXT)), 20), (Some(strip_of_bar(&LEFT)), 30)]);
        // All of it at rest: no further frame is asked for, and none draws a bar.
        assert_eq!(s.settle(AWAY), 0);
        // A window on the left display comes to the front.
        s.see(30, 3, &[(1, 10), (2, 20), (3, 30)]);
        assert!((10..60).contains(&s.settle(AWAY)), "it takes a moment to become strong");
        assert_eq!(strong(&mut s), [false, false, true]);
        assert_eq!((s.desk.origin, s.desk.k), (LEFT.origin, 1.0), "from then on that is where everything opens");
    }

    #[test]
    fn what_is_opened_comes_to_the_display_it_was_clicked_on() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        for (i, d) in [(1, NEXT), (2, LEFT), (0, MAIN)] {
            s.click(i, Part::Controls);
            s.desk.frame(AWAY, FRAME);
            let r = window_called("Orchard Control Center").unwrap();
            // The room around it is clear and may reach a pixel further than the display.
            assert!(r.0 > d.origin.0 && r.1 >= d.origin.1 && (d.right() - 60..d.right() + 2).contains(&r.2), "in the upper right corner: {r:?} on {d:?}");
            s.desk.close_menu();
            s.desk.fading = None;
            s.click(i, Part::Search);
            s.desk.frame(AWAY, FRAME);
            let r = window_called("Orchard Spotlight").unwrap();
            assert!(within(r, &d) && ((r.0 + r.2) / 2 - (d.origin.0 + d.right()) / 2).abs() < 80, "in the middle: {r:?} on {d:?}");
            s.desk.spotlight.drop_now();
            s.desk.bar.open = None;
            // The settings are opened with the other button on the empty middle.
            let (mut window, middle) = (0, (d.origin.0 + d.size.0 / 2, d.origin.1 + 5));
            s.desk.with_bar(i, |d| window = d.bar_layer.id());
            for input in [Input::RightDown, Input::RightUp] {
                s.desk.handle(Event::Mouse(window, input, middle.0, middle.1));
            }
            s.desk.frame(AWAY, FRAME);
            let r = window_called(t("Строка меню", "Menu Bar")).unwrap();
            assert!(within(r, &d) && r.1 > d.origin.1 + (bar::HEIGHT * d.k) as i32, "{r:?} on {d:?}");
            s.desk.prefs.drop_now();
        }
    }

    #[test]
    fn the_dock_goes_where_it_is_called() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        let dock = s.desk.dock_layer.id();
        assert!(within(place(&s.desk.dock_layer), &MAIN));
        assert_eq!(strip(dock).map(|r| (r.0, r.2, r.3)), Some((0, 3840, 2160)));
        for d in [NEXT, LEFT, MAIN] {
            let low = (d.origin.0 + 5, d.bottom() - 1);
            let from = s.desk.displays.dock;
            full::tests::call(d.id);
            assert!(s.desk.frame(low, FRAME) && s.desk.displays.dock == from, "first it leaves the old one");
            let frames = s.settle(low);
            // 0.185 s out and 0.16 s in.
            assert!((45..80).contains(&frames), "{frames}");
            let r = place(&s.desk.dock_layer);
            assert!(within(r, &d) && r.3 == d.bottom(), "{r:?} on {d:?}");
            let middle = (r.0 + r.2) / 2 - (d.origin.0 + d.right()) / 2;
            assert!(middle.abs() < 3, "{middle}");
            let kept = strip(dock).unwrap();
            assert_eq!((kept.0, kept.2, kept.3, kept.3 - kept.1), (d.origin.0, d.right(), d.bottom(), (s.desk.dock.reserved() * d.k).round() as i32));
        }
        // With the button down on an icon it stays.
        s.desk.pressed = Some("x".into());
        full::tests::call(2);
        s.settle(AWAY);
        assert_eq!(s.desk.displays.dock, 0);
    }

    use crate::ui::side::Side as DockSide;
    use crate::win::{bin, place as standing};

    #[test]
    fn a_dock_at_the_side_stands_at_the_outer_edge() {
        let _turn = turn();
        for (side, d, i) in [(DockSide::Left, LEFT, 2), (DockSide::Right, NEXT, 1)] {
            let mut s = Stand::new(&[MAIN, NEXT, LEFT], |s| s.dock_side = side);
            let r = place(&s.desk.dock_layer);
            assert!(s.desk.displays.dock == i && within(r, &d), "{side:?}: {r:?}");
            assert_eq!(if side == DockSide::Left { r.0 - d.origin.0 } else { d.right() - r.2 }, 0, "{r:?}");
            // The plate is in the middle between the bar and the lower end.
            let p = s.desk.dock.rest();
            assert!((p.cy() - (bar::HEIGHT + d.points().1) * 0.5).abs() < 0.1, "{p:?}");
            let depth = (s.desk.dock.reserved() * d.k).round() as i32;
            assert_eq!(strip(s.desk.dock_layer.id()), Some(Side::from(side).strip(&d, depth)));
            // What is opened on that display begins next to it, and on the others it is not in the way.
            let free = |s: &mut Stand, i: usize| s.desk.on(i, |d| d.free());
            let (here, there) = (free(&mut s, i), free(&mut s, 0));
            assert_eq!((here.2 - here.0, here.3), (d.points().0 - p.w - 6.0, d.points().1));
            assert_eq!(there, (0.0, 0.0, 2560.0, 1440.0));
            assert_eq!(s.settle(AWAY), 0);
            // When that display goes the Dock comes to the one that is the outermost now.
            s.plug(&[MAIN]);
            s.settle(AWAY);
            assert!(s.desk.displays.dock == 0 && within(place(&s.desk.dock_layer), &MAIN));
        }
    }

    #[test]
    fn the_dock_goes_to_another_edge_and_takes_its_strip_along() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        let dock = s.desk.dock_layer.id();
        for (side, d) in [(DockSide::Left, LEFT), (DockSide::Right, NEXT), (DockSide::Bottom, NEXT)] {
            s.desk.execute(crate::win::Command::Dock(standing::Set::Side(side)));
            let frames = s.settle(AWAY);
            // 0.42 s out, a tenth of nothing, 0.47 s in.
            assert!((135..160).contains(&frames), "{side:?}: {frames}");
            let r = place(&s.desk.dock_layer);
            assert!(within(r, &d) && s.desk.dock.side() == side && s.desk.dock_drawer.offset() == 0.0, "{side:?}: {r:?}");
            let depth = (s.desk.dock.reserved() * d.k).round() as i32;
            assert_eq!(strip(dock), Some(Side::from(side).strip(&d, depth)), "{side:?}");
        }
        drop(std::mem::replace(&mut s.desk.prefs.pen, config::Pen::new()));
        let file = std::fs::read_to_string(config::folder().join("settings.txt")).unwrap();
        assert!(config::parse(&file).dock_side == DockSide::Bottom && file.contains("\ndock_side=bottom\n"), "it is remembered");
    }

    #[test]
    fn a_dock_that_hides_comes_when_the_pointer_is_at_its_edge() {
        let _turn = turn();
        for side in DockSide::ALL {
            let mut s = Stand::new(&[MAIN, NEXT, LEFT], |s| (s.dock_side, s.dock_hide) = (side, true));
            let (d, dock) = (s.desk.displays.list()[s.desk.displays.dock], s.desk.dock_layer.id());
            assert!(s.desk.dock_drawer.gone() && strip(dock).is_none(), "{side:?}: windows get all of the room");
            let edge = match side {
                DockSide::Left => (d.origin.0, d.origin.1 + 700),
                DockSide::Bottom => (d.origin.0 + 700, d.bottom() - 1),
                DockSide::Right => (d.right() - 1, d.origin.1 + 700),
            };
            let run = |s: &mut Stand, p: (i32, i32), seconds: f32| (0..(seconds / FRAME) as i32).for_each(|_| {
                s.desk.frame(p, FRAME);
            });
            run(&mut s, edge, 0.10);
            assert!(s.desk.dock_drawer.gone(), "{side:?}: one that only passes brings nothing");
            run(&mut s, edge, 0.24);
            assert!(s.desk.dock_drawer.offset() == 0.0 && within(place(&s.desk.dock_layer), &d), "{side:?}");
            s.settle(AWAY);
            assert!(s.desk.dock_drawer.gone(), "{side:?}");
            // Turned off again it is there at once, with its strip.
            s.desk.execute(crate::win::Command::Dock(standing::Set::Hide(false)));
            s.settle(AWAY);
            assert!(s.desk.dock_drawer.offset() == 0.0 && strip(dock).is_some(), "{side:?}");
        }
    }

    #[test]
    fn a_new_size_moves_the_strip_once_the_line_is_let_go() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        let dock = s.desk.dock_layer.id();
        let before = strip(dock).unwrap();
        let r = s.desk.dock.line().unwrap();
        let at = (r.cx(), r.cy());
        s.desk.on(0, |d| {
            assert!(!d.touch_line((at.0 - 100.0, at.1)) && d.touch_line(at));
            d.dock.pull_line((at.0, at.1 + 16.0));
        });
        assert!(s.desk.dock.size == 40.0 && strip(dock) == Some(before));
        assert!(s.desk.on(0, |d| d.leave_line()) && !s.desk.on(0, |d| d.leave_line()));
        assert_eq!(strip(dock).unwrap().1 - before.1, 24, "16 points at 150 %");
        assert_eq!(s.desk.settings.size, 40.0);
    }

    #[test]
    fn menus_open_beside_a_dock_at_the_side() {
        let _turn = turn();
        for side in DockSide::ALL {
            let mut s = Stand::new(&[MAIN, NEXT, LEFT], |s| s.dock_side = side);
            let i = s.desk.displays.dock;
            let r = s.desk.dock.line().unwrap();
            s.desk.on(i, |d| d.open_line_menu((r.cx(), r.cy())));
            assert_eq!((s.desk.displays.menu, s.desk.bar.open), (i, None));
            let sheet = s.desk.menu.as_mut().unwrap().menus()[0].rect;
            let (left, _, right, bottom) = s.desk.dock.leaves();
            assert!(sheet.x > left && sheet.right() < right && sheet.bottom() < bottom, "{side:?}: {sheet:?}");
            let gap = match side {
                DockSide::Left => sheet.x - r.right(),
                DockSide::Bottom => r.y - sheet.bottom(),
                DockSide::Right => r.x - sheet.right(),
            };
            assert!((20.0..40.0).contains(&gap), "{side:?}: {gap}");
            s.desk.menu.as_mut().unwrap().draw(FRAME, &mut s.desk.text);
            let (r, d) = (window_called("Orchard Menu").unwrap(), s.desk.displays.list()[i]);
            assert!(within(r, &d), "{side:?}: {r:?} on {d:?}");
        }
    }

    #[test]
    fn the_bin_is_emptied_only_after_the_question() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        // Nothing is ever emptied here: this counts instead.
        let count = Arc::new(AtomicU32::new(0));
        let (own, (tell, done)) = (count.clone(), channel());
        let tell = std::sync::Mutex::new(tell);
        s.desk.bin = bin::Host::pretend(move || {
            own.fetch_add(1, SeqCst);
            tell.lock().unwrap().send(()).unwrap();
        });
        for (i, d) in [(1, NEXT), (2, LEFT)] {
            s.desk.on(i, |d| d.execute(crate::win::Command::EmptyTrash));
            s.settle(AWAY);
            let r = window_called("Orchard Question").unwrap();
            assert!(within(r, &d) && (r.1 + r.3) / 2 < (d.origin.1 + d.bottom()) / 2, "{r:?} on {d:?}");
            // Cancelled, with the button on the left.
            let (window, k) = (s.desk.bin.window().unwrap(), d.k);
            let button = |x: f32| (r.0 + ((r.2 - r.0) as f32 * x) as i32, r.3 - ((34.0 + 18.0 + 15.0) * k) as i32);
            for input in [Input::LeftDown, Input::LeftUp] {
                s.desk.handle(Event::Mouse(window, input, button(0.3).0, button(0.3).1));
            }
            s.settle(AWAY);
            assert!(window_called("Orchard Question").is_none());
            s.desk.on(i, |d| d.execute(crate::win::Command::EmptyTrash));
            s.settle(AWAY);
            assert_eq!(count.load(SeqCst), i as u32 - 1, "asking alone does nothing");
            while s.asked.try_recv().is_ok() {}
            let window = s.desk.bin.window().unwrap();
            for input in [Input::LeftDown, Input::LeftUp] {
                s.desk.handle(Event::Mouse(window, input, button(0.7).0, button(0.7).1));
            }
            done.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(s.asked.recv_timeout(Duration::from_secs(5)).is_ok_and(|a| matches!(a, Ask::Emptying)), "it looks empty at once");
            s.settle(AWAY);
        }
        assert_eq!(count.load(SeqCst), 2);
    }

    #[test]
    fn a_film_on_one_display_leaves_the_others_alone() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        full::tests::play(2, 20);
        s.settle(AWAY);
        let mut gone = Vec::new();
        s.desk.each_bar(|d| gone.push(d.bar_drawer.gone()));
        assert_eq!((gone, s.desk.dock_drawer.gone()), (vec![false, true, false], false));
        // At the upper edge there its bar comes back, on black, and leaves again.
        for _ in 0..40 {
            s.desk.frame((5000, 0), FRAME);
        }
        let mut seen = Vec::new();
        s.desk.each_bar(|d| seen.push((d.bar_drawer.offset(), d.bar.strip)));
        assert_eq!(seen, [(0.0, 0.0), (0.0, 1.0), (0.0, 0.0)]);
        assert_eq!(s.bars()[1].strength, 255, "nothing of the film is seen through it");
        s.settle(AWAY);
        let mut gone = Vec::new();
        s.desk.each_bar(|d| gone.push(d.bar_drawer.gone()));
        assert_eq!(gone, [false, true, false]);
        // Called to that display, the Dock is there over the film for as long as the pointer is.
        full::tests::call(2);
        let low = (4000, 1439);
        for _ in 0..100 {
            s.desk.frame(low, FRAME);
        }
        assert!(s.desk.displays.dock == 1 && s.desk.dock_drawer.offset() == 0.0);
        s.settle((5000, 700));
        assert!(s.desk.dock_drawer.gone());
        full::tests::play(2, 0);
        s.settle(AWAY);
        assert!(s.desk.dock_drawer.offset() == 0.0);
    }

    #[test]
    fn a_click_on_a_pale_bar_opens_its_menu_there() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        let mut windows = Vec::new();
        s.desk.each_bar(|d| windows.push((d.bar_layer.id(), d.bar.place(Part::Edit).unwrap())));
        for (i, d) in [(2, LEFT), (1, NEXT), (0, MAIN)] {
            let (window, r) = windows[i];
            let at = (d.origin.0 + (r.cx() * d.k) as i32, d.origin.1 + (r.cy() * d.k) as i32);
            s.desk.handle(Event::Mouse(window, Input::LeftDown, at.0, at.1));
            assert_eq!((s.desk.displays.bar, s.desk.displays.menu, s.desk.bar.open), (i, i, Some(Part::Edit)));
            assert_eq!((s.desk.snapshot.front_window, s.desk.origin), ([10, 20, 30][i], d.origin));
            // The worker still talks of the window before, and the menu stays.
            s.see(77, 1, &[(1, 10), (2, 20), (3, 30)]);
            assert!(s.desk.menu.is_some() && s.desk.displays.bar == i);
            assert!(s.desk.menu.as_mut().unwrap().covers((r.x + 20.0, bar::HEIGHT + 20.0)), "it hangs under its title");
            s.desk.close_menu();
            s.desk.leaving.clear();
            s.desk.displays.expected = None;
        }
    }

    #[test]
    fn displays_come_and_go() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        full::tests::call(2);
        s.settle((3900, 1439));
        s.see(20, 2, &[(1, 10), (2, 20), (3, 30)]);
        assert_eq!((s.desk.displays.dock, s.desk.displays.bar), (1, 1));
        // The one with the Dock and the bar in use is pulled out.
        s.plug(&[MAIN, LEFT]);
        s.settle(AWAY);
        assert_eq!(s.desk.displays.dock, 0);
        assert_eq!(s.places(), [(0, 0, 3840, 39), (-1920, -300, 0, -274)]);
        assert!(within(place(&s.desk.dock_layer), &MAIN));
        // The other one goes above, and is scaled.
        let above = Display { origin: (200, -1080), k: 1.25, ..LEFT };
        s.plug(&[MAIN, above]);
        s.settle(AWAY);
        assert_eq!(s.places()[1], (200, -1080, 2120, -1047));
        // It becomes the main one: everything is counted from there now.
        let (new, old) = (Display { origin: (0, 0), ..above }, Display { origin: (-200, 1080), ..MAIN });
        s.plug(&[new, old]);
        s.settle(AWAY);
        assert_eq!(s.places(), [(0, 0, 1920, 33), (-200, 1080, 3640, 1119)]);
        assert!(s.desk.displays.dock == 1 && within(place(&s.desk.dock_layer), &old), "the Dock stays where it was");
        // Only the resolution changes, and then nothing at all.
        s.plug(&[Display { size: (1280, 720), k: 1.0, ..new }]);
        s.settle(AWAY);
        assert_eq!(s.places(), [(0, 0, 1280, 26)]);
        assert!(within(place(&s.desk.dock_layer), &Display { size: (1280, 720), k: 1.0, ..new }));
        while s.asked.try_recv().is_ok() {}
        s.plug(&[Display { size: (1280, 720), k: 1.0, ..new }]);
        assert!(s.asked.try_iter().all(|a| matches!(a, Ask::Look)), "no wallpaper is made again");
        assert_eq!(s.settle(AWAY), 0);
    }

    #[test]
    fn a_change_of_the_displays_leaves_no_gap_below_a_bar() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        // The bar in the hand is that of the display in use, and becomes that of the first one.
        for (window, display, k) in [(20, 2, 1.25), (30, 3, 1.5), (10, 1, 2.0)] {
            s.see(window, display, &[(1, 10), (2, 20), (3, 30)]);
            s.settle(AWAY);
            s.plug(&[Display { k, ..MAIN }, NEXT, LEFT]);
            let mut all = Vec::new();
            s.desk.each_bar(|d| all.push((strip(d.bar_layer.id()), Some(strip_of_bar(&d.display())))));
            assert!(all.len() == 3 && all.iter().all(|(is, want)| is == want), "with {display} in use: {all:?}");
        }
        // Without a display its strips are gone too.
        s.plug(&[MAIN]);
        let held = || {
            shell::finish_errands();
            shell::tests::HELD.lock().unwrap().len()
        };
        assert_eq!(held(), 2, "one for the bar and one for the Dock");
        drop(s);
        assert_eq!(held(), 0, "nothing is kept once Orchard has ended");
    }

    /// The windows of Orchard on this thread.
    fn layers() -> Vec<HWND> {
        let mut all: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(own), LPARAM(&raw mut all as isize)) };
        all.retain(|h| apps::class_of(*h) == "OrchardLayer");
        all
    }

    #[test]
    fn a_new_explorer_is_told_everything_once() {
        use windows::Win32::UI::WindowsAndMessaging::{RegisterWindowMessageW, SendMessageW};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |_| {});
        window::take_events();
        // It tells every window, and Orchard has at least one for each bar and one for the Dock.
        let all = layers();
        assert!(all.len() >= 4);
        for h in all {
            unsafe { SendMessageW(h, RegisterWindowMessageW(w!("TaskbarCreated")), None, None) };
        }
        let asked = || {
            shell::finish_errands();
            shell::tests::STRIPS.lock().unwrap().len()
        };
        let before = asked();
        window::take_events().into_iter().for_each(|e| s.desk.handle(e));
        assert_eq!(asked() - before, 4, "every window of the user moves with each strip");
        let mut all = Vec::new();
        s.desk.each_bar(|d| all.push((strip(d.bar_layer.id()), Some(strip_of_bar(&d.display())))));
        assert!(all.iter().all(|(is, want)| is == want), "{all:?}");
    }

    #[test]
    fn a_window_that_never_comes_is_not_taken_for_the_one_in_front() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        let mut window = 0;
        s.desk.with_bar(1, |d| window = d.bar_layer.id());
        s.desk.handle(Event::Mouse(window, Input::LeftDown, 5000, 5));
        assert_eq!((s.desk.displays.bar, s.desk.snapshot.front_window), (1, 20));
        s.desk.give_up_waiting();
        assert_eq!(s.desk.displays.bar, 1, "it still has time");
        // It did not come, and the worker says nothing: for it nothing has changed.
        s.desk.displays.expected.as_mut().unwrap().1 = Instant::now() - PATIENCE * 2;
        s.desk.give_up_waiting();
        s.settle(AWAY);
        assert_eq!((s.desk.displays.bar, s.desk.snapshot.front_window, s.desk.snapshot.front.as_deref()), (0, 10, Some("10.exe")));
        assert!(s.desk.displays.expected.is_none());
        // Another window of that program came instead, such as a question that it asks: its menu stays open.
        s.desk.handle(Event::Mouse(window, Input::LeftDown, 5000, 5));
        s.desk.open_part(Part::Edit, 300.0);
        s.desk.take_snapshot(Snapshot { front_window: 21, front_display: 2, front: Some("20.exe".into()), fronts: vec![front(1, 10), front(2, 20)], ..Snapshot::default() });
        assert_eq!(s.desk.snapshot.front_window, 20);
        s.desk.displays.expected.as_mut().unwrap().1 = Instant::now() - PATIENCE * 2;
        s.desk.give_up_waiting();
        assert!(s.desk.menu.is_some() && s.desk.displays.bar == 1 && s.desk.snapshot.front_window == 21);
    }

    #[test]
    fn a_title_that_still_waits_does_not_stay_lit_on_the_other_display() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        // Its program takes its time to say what is in the menu, and then another window comes to the front.
        s.desk.bar.open = Some(Part::Own(0));
        s.see(20, 2, &[(1, 10), (2, 20)]);
        s.settle(AWAY);
        let mut open = Vec::new();
        s.desk.each_bar(|d| open.push(d.bar.open));
        assert_eq!((s.desk.displays.bar, open), (1, vec![None, None]));
    }

    #[test]
    fn nothing_moves_once_everything_is_closed() {
        let _turn = turn();
        for hides in [false, true] {
            let mut s = Stand::new(&[MAIN, NEXT, LEFT], |s| {
                s.dock_hide = hides;
                s.window_buttons = config::Buttons::Bar;
                if hides {
                    s.bar.hide = crate::ui::prefs::Hide::Always;
                }
            });
            assert_eq!(s.settle(AWAY), 0, "{hides}: at first");
            for (i, part) in [(1, Part::Controls), (2, Part::Search), (0, Part::Edit), (2, Part::Logo)] {
                s.click(i, part);
                (0..80).for_each(|_| {
                    s.desk.frame(AWAY, FRAME);
                });
                s.desk.close_menu();
                s.desk.close_spotlight(false);
                assert!(s.settle(AWAY) < 1000, "{hides}: {part:?} is closed");
                assert_eq!(s.settle(AWAY), 0, "{hides}: {part:?}");
            }
            s.desk.do_task(Task::Timer { wait: 600 });
            assert_eq!(s.settle(AWAY), 0, "{hides}: a timer only waits");
            s.plug(&[MAIN, LEFT]);
            s.settle(AWAY);
            assert_eq!(s.settle(AWAY), 0, "{hides}: with a display less");
        }
    }

    #[test]
    fn finder_can_keep_a_folder_and_an_application_without_duplicates() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let path = config::folder().join("Данные");
        let before = s.desk.shelf.all.len();
        s.desk.keep_item(path.clone(), None);
        s.desk.shelf.all.last_mut().unwrap().pile = false;
        s.desk.keep_item(path, None);
        assert_eq!(s.desk.shelf.all.len(), before + 1);
        assert!(!s.desk.shelf.all.last().unwrap().pile);
        let pin = apps::Pin { id: "app.exe".into(), name: "Program".into(), target: "app.exe".into() };
        for _ in 0..2 {
            s.desk.keep_item(pin.target.clone().into(), Some(pin.clone()));
        }
        assert_eq!(s.desk.pins, [pin]);
        s.settle(AWAY);
        assert!(s.desk.dock.icon_at_rest("app.exe").is_some());
        // Other tests on this process use the same isolated home.
        s.desk.shelf.all.truncate(before);
        s.desk.save_shelf();
        s.desk.pins.clear();
        s.desk.save_pins();
    }

    #[test]
    fn a_window_in_the_dock_has_its_own_actions_and_goes_away_when_restored() {
        use crate::win::{Command, worker::TRASH};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let mut snap = Snapshot::default();
        let windows = [31, 32].map(|hwnd| apps::Window { hwnd, title: format!("File {hwnd}"), minimized: true });
        snap.apps = vec![Running { id: "app.exe".into(), windows: windows.into() }];
        s.desk.take_snapshot(snap.clone());
        assert_eq!(s.desk.minis.tiles().count(), 0);
        s.desk.execute(Command::Dock(standing::Set::Windows(true)));
        s.settle(AWAY);
        let key = s.desk.minis.tiles().next().unwrap().key;
        let r = s.desk.dock.icon_at_rest(&key).unwrap();
        assert!(r.x < s.desk.dock.icon_at_rest(TRASH).unwrap().x);
        assert!(s.desk.dock.icon_at_rest("app.exe").is_some());
        assert_eq!(s.desk.windows_of(&key), [31]);
        assert_eq!(s.desk.windows_of("app.exe"), [31, 32]);
        let menu = s.desk.tile_menu(&key);
        assert!(matches!(&menu[0].command, Some(Command::Tile(id)) if id == &key));
        assert!(matches!(&menu[1].command, Some(Command::Close(id)) if id == &key));
        snap.apps[0].windows[0].minimized = false;
        s.desk.take_snapshot(snap);
        s.settle(AWAY);
        assert!(s.desk.windows_of(&key).is_empty());
        assert!(s.desk.dock.icon(&key).is_none());
        assert_eq!(s.desk.minis.tiles().count(), 1);
        s.desk.execute(Command::Dock(standing::Set::Windows(false)));
        s.settle(AWAY);
        assert_eq!(s.desk.minis.tiles().count(), 0);
    }

    #[test]
    fn apps_can_leave_the_dock_and_come_back_and_hover_comes_to_rest() {
        use crate::win::{Command, worker::APPS};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let icon = s.desk.dock.icon_at_rest(APPS).unwrap();
        let pointer = ((icon.cx() * MAIN.k) as i32, (icon.cy() * MAIN.k) as i32);
        assert!((1..180).contains(&s.settle(pointer)));
        assert!(s.desk.dock.is_named() && !s.desk.frame(pointer, FRAME));
        assert!(s.settle(AWAY) > 0 && !s.desk.dock.is_named());
        let menu = s.desk.tile_menu(APPS);
        assert_eq!(menu.len(), 2);
        assert!(matches!(&menu[1].command, Some(Command::Tile(id)) if id == APPS));
        s.desk.execute(menu[0].command.clone().unwrap());
        assert!(s.settle(AWAY) > 0 && s.desk.dock.icon_at_rest(APPS).is_none());
        assert!(s.desk.dock.icon_at_rest(&worker::finder()).is_some());
        s.desk.execute(Command::Dock(standing::Set::Apps(true)));
        s.settle(AWAY);
        assert_eq!(s.desk.dock.icon_at_rest(APPS), Some(icon));
    }

    #[test]
    fn another_title_of_a_window_does_not_draw_the_dock() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let looks = std::sync::Arc::default();
        let seen = |title: &str, more: bool| {
            let window = |hwnd, title: &str| apps::Window { hwnd, title: title.into(), minimized: false };
            let mut all = vec![Running { id: "c:\\a.exe".into(), windows: vec![window(10, title)] }];
            all.extend(more.then(|| Running { id: "c:\\b.exe".into(), windows: vec![window(11, "b")] }));
            Snapshot { front_window: 10, front_display: 1, front: Some("c:\\a.exe".into()), apps: all, looks: std::sync::Arc::clone(&looks), ..Snapshot::default() }
        };
        s.desk.take_snapshot(seen("1:00", false));
        assert!(s.settle(AWAY) > 0, "a new program comes");
        s.desk.take_snapshot(seen("1:01", false));
        assert_eq!((s.desk.windows_of("c:\\a.exe"), s.settle(AWAY)), (vec![10], 0));
        s.desk.take_snapshot(seen("1:01", true));
        assert!(s.settle(AWAY) > 0);
    }

    #[test]
    fn everything_can_stay_on_the_main_display() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT, LEFT], |s| s.all_displays = false);
        assert_eq!(s.bars().len(), 1);
        s.see(20, 2, &[]);
        full::tests::call(2);
        s.settle((3900, 1439));
        assert!(s.desk.displays.dock == 0 && s.bars()[0].strength > 230, "a window somewhere else does not make it pale");
    }

    /// `cargo test --profile quick --lib -- --ignored --nocapture what_displays_cost`
    #[test]
    #[ignore = "measures"]
    fn what_displays_cost() {
        let _turn = turn();
        for all in [&[MAIN][..], &[MAIN, NEXT], &[MAIN, NEXT, LEFT]] {
            let mut s = Stand::new(all, |_| {});
            let time = |s: &mut Stand, n: u32, f: &dyn Fn(&mut Desk)| {
                let t = Instant::now();
                (0..n).for_each(|_| f(&mut s.desk));
                t.elapsed().as_secs_f64() * 1e6 / n as f64
            };
            let rest = time(&mut s, 2000, &|d| {
                d.frame(AWAY, FRAME);
            });
            let clock = time(&mut s, 2000, &|d| d.tick_clock());
            let dock = time(&mut s, 50, &|d| {
                d.dock_dirty = true;
                d.frame(AWAY, FRAME);
            });
            let glass = time(&mut s, 20, &|d| d.each_bar(Desk::refresh_bar_glass));
            let dock_glass = time(&mut s, 20, &|d| d.on(0, Desk::refresh_dock_glass));
            println!("the Dock drawn {dock:.0} µs, other colours for all bars {glass:.0} µs and for the Dock {dock_glass:.0} µs");
            let drawn = time(&mut s, 50, &|d| {
                d.each_bar(|d| d.bar_dirty = true);
                d.frame(AWAY, FRAME);
            });
            println!("{} displays: a frame in which nothing happens {rest:.1} µs, a look at the clock {clock:.1} µs, all bars drawn {drawn:.0} µs", all.len());
        }
    }

    fn front(display: isize, window: isize) -> Front {
        Front { display, window, program: format!("{window}.exe") }
    }

    #[test]
    fn the_highest_window_of_a_display_has_its_bar() {
        // The one in front is on the second display, right behind it lie two on the first.
        let all = [front(2, 20), front(1, 10), front(1, 11), front(2, 21), front(3, 30)];
        assert_eq!(highest(all.into_iter()), [front(2, 20), front(1, 10), front(3, 30)]);
        assert_eq!(highest(std::iter::empty()), []);
    }

    #[test]
    fn what_was_seen_before_a_click_does_not_take_it_back() {
        let d = Display { id: 1, origin: (0, 0), size: (1920, 1080), k: 1.0 };
        let mut h = Host::new(&[d, Display { id: 2, origin: (-1920, 0), ..d }]);
        let seen = |window, display| Snapshot { front_window: window, front_display: display, front: Some(format!("{window}.exe")), ..Snapshot::default() };
        let last = seen(20, 2);
        let mut s = seen(10, 1);
        h.wait_for_expected(&mut s, &last);
        assert_eq!(s.front_window, 10, "without a click everything is taken as it is");
        h.expected = Some((20, Instant::now(), seen(10, 1)));
        h.wait_for_expected(&mut s, &last);
        assert_eq!((s.front_window, s.front_display, s.front.as_deref()), (20, 2, Some("20.exe")));
        // It has come, and from then on the user may go anywhere.
        h.wait_for_expected(&mut seen(20, 2), &last);
        let mut s = seen(10, 1);
        h.wait_for_expected(&mut s, &last);
        assert_eq!(s.front_window, 10);
        // Or it never does.
        h.expected = Some((20, Instant::now() - PATIENCE * 2, seen(10, 1)));
        h.wait_for_expected(&mut s, &last);
        assert!(s.front_window == 10 && h.expected.is_none());
    }

    #[test]
    fn there_is_always_a_main_display() {
        for everywhere in [true, false] {
            let all = list(everywhere);
            assert!(all[0].is_main() && all.iter().filter(|d| d.is_main()).count() == 1, "{all:?}");
            assert!(everywhere || all.len() == 1);
            // No pixel is on two of them.
            assert!(all.iter().all(|d| all.iter().filter(|o| o.has(d.origin)).count() == 1), "{all:?}");
        }
    }

    /// Without a word about what is open: `cargo test --lib -- --ignored --nocapture which_displays_there_are`
    #[test]
    #[ignore = "says what is on this computer"]
    fn which_displays_there_are() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let t = Instant::now();
        let all = list(true);
        println!("{:?} for {all:#?}", t.elapsed());
        let programs = apps::running(&[]);
        let t = Instant::now();
        let (display, tops) = fronts(unsafe { GetForegroundWindow() }.0 as isize, false, &programs);
        println!("{:?} to find the window on top of {} of them, the one in front is on {display}", t.elapsed(), tops.len());
        let t = Instant::now();
        let pictures = super::super::system::wallpaper_files(&all);
        println!("{:?} to find the wallpapers, {} different ones", t.elapsed(), pictures.iter().map(|p| &p.0).collect::<std::collections::HashSet<_>>().len());
    }

    #[test]
    fn a_note_comes_where_the_user_is_and_waits_there() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        s.see(20, 2, &[(1, 10), (2, 20)]);
        s.desk.do_task(Task::Timer { wait: 0 });
        s.settle(AWAY);
        let r = window_called("Orchard Note").expect("the timer has gone off");
        assert!(within(r, &NEXT) && r.2 == NEXT.right(), "{r:?}");
        // The user goes to the other display: it stays, waits for a click and costs nothing.
        s.see(10, 1, &[(1, 10), (2, 20)]);
        s.settle(AWAY);
        assert_eq!((window_called("Orchard Note"), s.desk.frame(AWAY, FRAME)), (Some(r), false));
        let mut all: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(own), LPARAM(&raw mut all as isize)) };
        let window = all.iter().map(|h| h.0 as isize).find(|h| s.desk.owns_note(*h)).unwrap();
        for input in [Input::LeftDown, Input::LeftUp] {
            s.desk.handle(Event::Mouse(window, input, (r.0 + r.2) / 2, (r.1 + r.3) / 2));
        }
        s.settle(AWAY);
        assert_eq!(window_called("Orchard Note"), None);
        // The next one comes to the display that is in use now, and is shown again when that gets another scale.
        s.desk.do_task(Task::Timer { wait: 0 });
        s.settle(AWAY);
        assert!(within(window_called("Orchard Note").unwrap(), &MAIN));
        s.plug(&[Display { k: 2.0, ..MAIN }]);
        s.settle(AWAY);
        assert!(within(window_called("Orchard Note").unwrap(), &MAIN));
    }

    #[test]
    fn an_action_is_written_on_the_display_where_spotlight_is() {
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        s.see(20, 2, &[(1, 10), (2, 20)]);
        s.desk.toggle_spotlight(View::All);
        for c in "таймер".chars() {
            s.desk.handle(Event::Char(c));
        }
        let none = window::Mods { ctrl: false, shift: false, alt: false };
        for key in [VK_TAB, VK_RETURN] {
            s.desk.handle(Event::Key(key.0, none));
            (0..90).for_each(|_| {
                s.desk.frame(AWAY, FRAME);
            });
        }
        // It has gone, and the timer runs; nothing is told of before its time.
        (0..60).for_each(|_| {
            s.desk.frame(AWAY, FRAME);
        });
        assert_eq!((window_called("Orchard Spotlight"), window_called("Orchard Note")), (None, None));
        assert_eq!(s.desk.timers(), [600]);
    }
}
