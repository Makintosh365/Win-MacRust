//! Mission Control on the real desktop. A window as large as the main display covers everything: on it lies the picture
//! of the desktop, and over that Windows draws live thumbnails of the windows. Only these move, the windows never do.
//! The strip, the frame and the caption are windows of their own above it, under the Dock and the menu bar.

mod office;
mod pictures;
mod slide;

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

pub use office::Target;
use office::{Answer, Around, Office, Order};
use pictures::Pictures;
use slide::{Pane, Passage, Way};

use super::apps;
use super::window::{self, Layer};
use super::worker::{Look, Snapshot};
use super::{actions, desks, held, split, system};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::Backdrop;
use crate::gfx::text::Text;
use crate::ui::bar;
use crate::ui::displays::Display;
use crate::ui::mission::{self, Act, CROSS_ROOM, Can, Caption, Desk, Kind, Mission};

/// If the picture of the desktop is not there by then, the shell hangs and there will be no overview.
const PATIENCE: Duration = Duration::from_millis(700);
/// Frames for which everything stays covered after the chosen window was asked to the front.
const COVER: u8 = 3;

type Looks = Arc<HashMap<String, Look>>;

/// A display: where it is on the desktop, and how many pixels it has to a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub area: RECT,
    pub k: f32,
}

impl From<&Display> for View {
    fn from(d: &Display) -> View {
        View { area: RECT { left: d.origin.0, top: d.origin.1, right: d.right(), bottom: d.bottom() }, k: d.k }
    }
}

impl View {
    #[cfg(test)]
    pub fn main() -> View {
        (&super::displays::list(true)[0]).into()
    }

    /// The one on which most of a window is.
    pub fn of(h: HWND) -> Option<View> {
        unsafe {
            let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            GetMonitorInfoW(m, &mut info).as_bool().then_some(View { area: info.rcMonitor, k: (x as f32 / 96.0).max(0.5) })
        }
    }

    /// In pixels, and in points.
    pub fn size(&self) -> (i32, i32) {
        (self.area.right - self.area.left, self.area.bottom - self.area.top)
    }

    pub fn points(&self) -> (f32, f32) {
        let (w, h) = self.size();
        (w as f32 / self.k, h as f32 / self.k)
    }

    /// A place on the desktop in points from the corner of the display.
    pub fn within(&self, r: RECT) -> Rect {
        Rect::new((r.left - self.area.left) as f32, (r.top - self.area.top) as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32).scale(1.0 / self.k)
    }

    pub fn has(&self, h: HWND) -> bool {
        View::of(h).is_some_and(|v| v.area == self.area)
    }

    /// Shows a canvas at a place in points of the display.
    fn show(&self, layer: &mut Layer, c: &Canvas, x: f32, y: f32) {
        layer.show(c, self.area.left + (x * self.k).round() as i32, self.area.top + (y * self.k).round() as i32);
    }
}

/// What another thread has found out.
enum Found {
    /// The picture of the desktop is on the stage.
    Drawn,
    /// A small copy of it, for the strip.
    Paper(Bitmap),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// For the picture of the desktop. Nothing can be seen yet.
    Waiting,
    Shown,
    /// Everything is back in its place, the chosen window comes to the front underneath.
    Covering(u8),
}

pub enum Step {
    Going,
    /// It is over.
    Over,
    Failed,
}

/// What the overview keeps from one time to the next: the thread that knows the desktops.
#[derive(Default)]
pub struct Host {
    office: Option<Office>,
    /// How often it was asked to look around. A late answer is for somebody who is not there any more.
    turn: u32,
}

impl Host {
    fn office(&mut self) -> &Office {
        self.office.get_or_insert_with(Office::open)
    }

    fn look(&mut self, view: View, over: isize, looks: Looks) -> u32 {
        self.turn += 1;
        let turn = self.turn;
        self.office().order(Order::Look(turn, view, over, looks));
        turn
    }

    /// The Explorer has started anew: the old one does not answer any more.
    pub fn renew(&mut self) {
        self.office = None;
    }
}

enum Then {
    NewDesk,
    /// So many desktops to the right.
    Walk(i32),
}

/// Whether two desktops have different pictures on them.
fn is_other_picture(a: &Target, b: &Target) -> bool {
    matches!((a, b), (Target::Desktop { id: Some(a), .. }, Target::Desktop { id: Some(b), .. }) if !desks::look_alike(a, b))
}

/// A desktop as it looks when nothing is in the way, in points of its display.
fn pane_of(d: &Desk, view: View) -> Pane {
    let (w, h) = view.points();
    Pane { paper: d.kind == Kind::Desktop, windows: d.sheets.iter().map(|s| (s.window, Rect::new(s.rect.x * w, s.rect.y * h, s.rect.w * w, s.rect.h * h))).collect() }
}

/// The windows that will be there for the keyboard.
fn seen_on(d: &Desk) -> Vec<isize> {
    if d.kind == Kind::Desktop { d.sheets.iter().map(|s| s.window).collect() } else { Vec::new() }
}

/// To the next desktop, or to what fills one, without the overview: for the keys.
pub struct Walk {
    right: bool,
    view: View,
    dock: HWND,
    /// Hidden: only the picture of the desktop is needed.
    paper: Option<Stage>,
    drawn: bool,
    turn: u32,
    around: Option<Around>,
    found: Receiver<Found>,
    asked: Instant,
    passage: Option<Passage>,
}

impl Walk {
    /// `over` is the window that fills the display now, or zero.
    pub fn new(host: &mut Host, view: View, over: isize, dock: HWND, looks: Looks, right: bool) -> Option<Walk> {
        let paper = Stage::new(view.area, dock).ok()?;
        let (tell, found) = channel();
        explore(paper.hwnd.0 as isize, view, tell);
        let turn = host.look(view, over, looks);
        Some(Walk { right, view, dock, paper: Some(paper), drawn: false, turn, around: None, found, asked: Instant::now(), passage: None })
    }

    /// Moves it on. `false` when it is over.
    pub fn frame(&mut self, host: &mut Host, dt: f32) -> bool {
        if let Some(p) = &mut self.passage {
            return p.step(host.office(), if super::genie::is_wanted() { dt } else { 10.0 });
        }
        self.drawn |= self.found.try_iter().any(|f| matches!(f, Found::Drawn));
        while let Ok(a) = host.office().answers.try_recv() {
            if let Answer::Around(turn, a) = a
                && turn == self.turn
            {
                self.around = Some(a);
            }
        }
        let Some(a) = self.around.as_ref().filter(|_| self.drawn) else { return self.asked.elapsed() < PATIENCE };
        let from = a.current;
        let Some(to) = (if self.right { from.checked_add(1).filter(|i| *i < a.desks.len()) } else { from.checked_sub(1) }) else { return false };
        if is_other_picture(&a.targets[from], &a.targets[to]) {
            actions::switch_desktop(if self.right { 1 } else { -1 });
            return false;
        }
        let way = Way { from: a.targets[from], to: a.targets[to], by: a.targets[to].desk() as i32 - a.targets[from].desk() as i32, all: a.targets.clone(), windows: seen_on(&a.desks[to]) };
        let Some(paper) = self.paper.take() else { return false };
        let at = paper.hwnd;
        self.passage = Passage::new(self.view, self.dock, at, Some(paper), [from, to].map(|i| pane_of(&a.desks[i], self.view)), self.right, way);
        self.passage.is_some()
    }
}

pub struct Overview {
    mission: Mission,
    /// Live pictures on the strip. Without them only the icons of the windows are there.
    pictures: Option<Pictures>,
    stage: Stage,
    thumbs: Vec<(isize, Thumb)>,
    /// The program over which this has opened, or two of them with their ground, the lowest first.
    veil: Vec<(Thumb, Rect)>,
    _black: Option<Source>,
    /// What filled the display when it opened.
    over: isize,
    around: Around,
    turn: u32,
    strip: Layer,
    strip_canvas: Canvas,
    /// The glass of the strip.
    sheet: Canvas,
    cross: Layer,
    light: Light,
    drawn: bool,
    paper: Option<Bitmap>,
    found: Receiver<Found>,
    asked: Instant,
    state: State,
    chosen: Option<isize>,
    /// The way to another desktop has begun.
    passage: Option<Passage>,
    /// What is done by keys once everything is back.
    then: Option<Then>,
    /// The window in front: when another one comes there, the user is somewhere else already.
    front: isize,
    escape: bool,
    /// The Dock, under which everything lies.
    dock: HWND,
    view: View,
}

impl Overview {
    /// For the windows of a display. `free` is what the Dock leaves of it, in points: left, upper, right and lower end, and
    /// `over` the window that fills the display now, or zero.
    #[allow(clippy::too_many_arguments)]
    pub fn open(host: &mut Host, s: &Snapshot, view: View, over: isize, free: (f32, f32, f32, f32), dock: HWND, behind: &Backdrop, text: &mut Text) -> windows::core::Result<Overview> {
        let (points, k) = (view.points(), view.k);
        let mut windows = windows_here(s, view);
        windows.retain(|w| !office::fills(w.id, view));
        let mission = Mission::between(windows, points, (free.0, bar::HEIGHT, free.2, free.3));
        let mission = if over != 0 { mission.over_full() } else { mission };
        let (strip, light, cross) = (over_the_stage()?, Light::new()?, over_the_stage()?);
        let stage = Stage::new(view.area, dock)?;
        // What was registered last lies on top, so the window in front comes last.
        let ids: Vec<isize> = mission.places().map(|p| p.0).collect();
        let thumbs = ids.iter().rev().filter_map(|&id| Some((id, Thumb::new(stage.hwnd, id)?))).collect();
        // The program that fills the display lies above all of them.
        let mut black = Canvas::new(8, 8);
        black.px.fill([0, 0, 0, 255]);
        let black = (over != 0).then(|| Source::new(&black)).flatten();
        let whole = Rect::new(0.0, 0.0, view.size().0 as f32, view.size().1 as f32);
        let mut veil = Vec::new();
        if let Some(ground) = &black {
            veil.extend(Thumb::new(stage.hwnd, ground.id()).map(|t| (t, whole)));
            for w in split::on_ground(over).map_or(vec![over], |two| two.to_vec()) {
                let place = frame_of(HWND(w as *mut _)).map(|r| pixels(view.within(r), k));
                veil.extend(place.zip(Thumb::new(stage.hwnd, w)).map(|(r, t)| (t, r)));
            }
        }
        let (tell, found) = channel();
        explore(stage.hwnd.0 as isize, view, tell);
        let turn = host.look(view, over, s.looks.clone());
        let mut o = Overview {
            strip_canvas: Canvas::new(view.size().0, (mission.strip_room() * k).ceil() as i32),
            sheet: mission.sheet(behind, k),
            mission,
            pictures: Pictures::new(view, dock),
            stage,
            thumbs,
            veil,
            _black: black,
            over,
            around: Around::default(),
            turn,
            strip,
            cross,
            light,
            drawn: false,
            paper: None,
            found,
            asked: Instant::now(),
            state: State::Waiting,
            chosen: None,
            passage: None,
            then: None,
            front: unsafe { GetForegroundWindow() }.0 as isize,
            escape: held(VK_ESCAPE),
            dock,
            view,
        };
        if o.pictures.is_some() {
            o.mission.set_live();
        }
        // One name stands there also before the desktops are counted.
        o.mission.set_desks(vec![Desk::default()], 0, Can::default(), text);
        // A window that Windows makes no thumbnail of would only be a hole.
        let lost: Vec<isize> = o.mission.places().map(|p| p.0).filter(|id| !o.thumbs.iter().any(|t| t.0 == *id)).collect();
        lost.into_iter().for_each(|id| o.mission.remove(id));
        Ok(o)
    }

    pub fn id(&self) -> isize {
        self.stage.hwnd.0 as isize
    }

    /// Everything goes back, a chosen window to the front.
    pub fn close(&mut self, chosen: Option<isize>) {
        if self.mission.closing() || self.passage.is_some() {
            return;
        }
        // Programs may have moved their windows in the meantime.
        let ids: Vec<isize> = self.mission.places().map(|p| p.0).collect();
        for id in ids {
            if let Some(r) = frame_of(HWND(id as *mut _)) {
                self.mission.set_home(id, self.view.within(r));
            }
        }
        self.chosen = chosen.filter(|id| self.thumbs.iter().any(|t| t.0 == *id));
        self.mission.close(self.chosen);
        // The new thumbnail lies on top of all others. The old one goes only when the new one is in its place.
        if let Some(id) = self.chosen
            && let Some(top) = Thumb::new(self.stage.hwnd, id)
            && let Some((_, place)) = self.mission.places().find(|p| p.0 == id)
            && top.put_within(pixels(place, self.view.k), self.whole(), 1.0)
        {
            self.thumbs.retain(|t| t.0 != id);
            self.thumbs.push((id, top));
        }
    }

    /// Asked for again: if it was closing, it turns round.
    pub fn reopen(&mut self) {
        if !matches!(self.state, State::Covering(_)) && self.passage.is_none() {
            (self.chosen, self.then) = (None, None);
            self.mission.reopen();
        }
    }

    pub fn closing(&self) -> bool {
        self.mission.closing()
    }

    /// Whether it ends with something that fills the display.
    pub fn leads_to_full(&self) -> bool {
        self.mission.returns() || self.passage.as_ref().is_some_and(Passage::leads_to_full)
    }

    pub fn press(&mut self, at: (f32, f32)) {
        if self.passage.is_none() {
            self.mission.press(at);
        }
    }

    pub fn release(&mut self, host: &mut Host, at: (f32, f32), text: &mut Text) {
        let able = self.around.can.change;
        match self.mission.release(at, text) {
            Some(Act::Window(id)) => self.close(Some(id)),
            Some(Act::Close) => self.close(None),
            Some(Act::Go(key)) => self.go(host, key),
            Some(Act::NewDesk) if able => host.office().order(Order::Add),
            Some(Act::NewDesk) => {
                self.then = Some(Then::NewDesk);
                self.close(None);
            }
            Some(Act::Remove(key)) => match self.target(key) {
                Some(Target::Desktop { id: Some(id), .. }) => {
                    if let Some((heir, Target::Desktop { id: Some(to), .. })) = self.heir(key) {
                        host.office().order(Order::Remove { id, heir: to, keys: (key, heir) });
                    }
                }
                Some(Target::Pair { ground, .. }) => {
                    // They part where everybody can see it.
                    self.close(None);
                    split::part(ground);
                }
                _ => {}
            },
            Some(Act::Moved(key)) => {
                let before = self.mission.desks().iter().take_while(|d| d.key != key).filter(|d| d.kind == Kind::Desktop).count();
                if let Some(Target::Desktop { id: Some(id), .. }) = self.target(key) {
                    host.office().order(Order::Shift { id, to: before });
                }
            }
            Some(Act::Send(window, key)) => {
                if let Some(Target::Desktop { id: Some(id), .. }) = self.target(key) {
                    host.office().order(Order::Send { window, id, key });
                }
            }
            Some(Act::Nothing) | None => {}
        }
    }

    /// What a picture in the strip leads to. Its key counts from the last time the strip was filled.
    fn target(&self, key: u32) -> Option<Target> {
        let first = self.around.desks.first()?.key;
        self.around.targets.get(key.checked_sub(first)? as usize).copied()
    }

    /// The desktop next to one, to the left if there is one, which gets its windows.
    fn heir(&self, key: u32) -> Option<(u32, Target)> {
        let all: Vec<u32> = self.mission.desks().iter().filter(|d| d.kind == Kind::Desktop).map(|d| d.key).collect();
        let i = all.iter().position(|k| *k == key)?;
        let heir = if i > 0 { all[i - 1] } else { *all.get(1)? };
        self.target(heir).map(|t| (heir, t))
    }

    fn whole(&self) -> Rect {
        Rect::new(0.0, 0.0, self.view.size().0 as f32, self.view.size().1 as f32)
    }

    /// Everything here leaves to one side, and what the picture shows comes from the other.
    fn go(&mut self, host: &mut Host, key: u32) {
        let place = |key: u32| self.mission.desks().iter().position(|d| d.key == key);
        let (Some(from), Some(to), Some(a), Some(b)) = (place(self.mission.current()), place(key), self.target(self.mission.current()), self.target(key)) else { return };
        let desk = &self.mission.desks()[to];
        let old = Pane { paper: true, windows: self.mission.places().collect() };
        // The desktops may have been moved here since they were counted.
        let all: Vec<Target> = self.mission.desks().iter().filter_map(|d| self.target(d.key)).collect();
        let mut desks = all.iter().filter(|t| matches!(t, Target::Desktop { .. })).map(Target::desk).collect::<Vec<_>>();
        let place = |t: Target| desks.iter().position(|d| *d == t.desk()).unwrap_or(0);
        let by = place(b) as i32 - place(a) as i32;
        desks.clear();
        if is_other_picture(&a, &b) {
            // Only Windows has the picture of the other one: its own way is better than a wrong one.
            self.then = Some(Then::Walk(by));
            return self.close(None);
        }
        let way = Way { from: a, to: b, by, all, windows: seen_on(desk) };
        let Some(p) = Passage::new(self.view, self.dock, self.stage.hwnd, None, [old, pane_of(desk, self.view)], to > from, way) else { return };
        self.light.hide();
        self.cross.hide();
        // The strip leaves above it.
        put_under(p.window(), self.strip.hwnd);
        self.mission.depart();
        self.passage = Some(p);
        // It is there already: this only keeps it from ending before the first step.
        host.office();
    }

    /// One frame. `at` is the pointer, unless it is over something that lies above, `keys` whether Esc is meant for the
    /// overview.
    pub fn frame(&mut self, host: &mut Host, at: Option<(f32, f32)>, keys: bool, dt: f32, text: &mut Text, dark: bool) -> Step {
        let (mut stale, mut news) = (false, false);
        while let Ok(f) = self.found.try_recv() {
            match f {
                Found::Drawn => self.drawn = true,
                Found::Paper(p) => {
                    if let Some(pictures) = &mut self.pictures {
                        pictures.set_paper(&p);
                    }
                    (self.paper, news) = (Some(p), true);
                }
            }
        }
        while let Ok(a) = host.office().answers.try_recv() {
            news |= self.hear(a, text);
        }
        if self.state == State::Waiting {
            if self.mission.closing() {
                return Step::Over;
            }
            if !self.drawn {
                return if self.asked.elapsed() > PATIENCE { Step::Failed } else { Step::Going };
            }
            self.place();
            self.stage.reveal();
            self.state = State::Shown;
            return Step::Going;
        }
        if let State::Covering(left) = self.state {
            self.state = State::Covering(left.saturating_sub(1));
            return if left == 0 { self.end() } else { Step::Going };
        }
        if let Some(p) = &mut self.passage {
            let going = p.step(host.office(), if super::genie::is_wanted() { dt } else { 10.0 });
            if self.mission.step(dt).strip {
                self.show_strip(text);
                self.show_pictures();
            }
            return if going { Step::Going } else { Step::Over };
        }
        stale |= self.leave_out(|h| unsafe { !IsWindow(Some(h)).as_bool() || IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() });
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if front != self.front {
            // The one that was in front may just have been closed: then nobody has gone anywhere.
            if front != 0 && unsafe { IsWindow(Some(HWND(self.front as *mut _))) }.as_bool() {
                self.close(None);
            }
            if front != 0 {
                self.front = front;
            }
        }
        let before = std::mem::replace(&mut self.escape, held(VK_ESCAPE));
        if self.escape && !before && keys {
            self.close(None);
        }
        self.mission.point(at);
        let moved = self.mission.step(dt);
        if moved.windows {
            stale |= self.place();
        }
        if moved.strip || news {
            self.show_strip(text);
        }
        if moved.windows || moved.strip || news {
            self.show_pictures();
        }
        if moved.lit || moved.windows || stale {
            let (lit, caption) = (self.mission.lit().map(|l| l.1), self.mission.caption(text));
            self.light.show(self.view, lit, caption, self.dock, text, dark);
        }
        if self.mission.gone() {
            if let Some(id) = self.chosen {
                actions::activate(&[id]);
                // What filled the display before makes room for the desktop with that window.
                self.around.targets.iter().filter(|t| self.over != 0 && t.is(self.over)).for_each(|t| office::park(t, self.view));
            }
            self.state = State::Covering(if self.chosen.is_some() { COVER } else { 0 });
        }
        Step::Going
    }

    fn end(&self) -> Step {
        match self.then {
            Some(Then::NewDesk) => actions::press(actions::NEW_DESKTOP),
            Some(Then::Walk(by)) => actions::switch_desktop(by),
            None => {}
        }
        Step::Over
    }

    /// Something about the desktops. Returns whether the strip looks different now.
    fn hear(&mut self, a: Answer, text: &mut Text) -> bool {
        match a {
            Answer::Around(turn, _) if turn != self.turn => return false,
            // Nothing can be asked for before it is known what there is: that was asked by an overview that is gone.
            Answer::Added(_) | Answer::Removed(..) | Answer::Sent(..) if self.around.targets.is_empty() => return false,
            Answer::Around(_, new) => {
                self.around = new;
                self.mission.set_desks(self.around.desks.clone(), self.around.current, self.around.can, text);
                // From now on they have the keys by which they are known.
                self.around.desks = self.mission.desks().to_vec();
            }
            Answer::Added(id) => {
                let key = self.mission.add_desk(Desk::default(), text);
                let desk = self.around.targets.iter().filter(|t| matches!(t, Target::Desktop { .. })).count();
                // Keys go on counting: whatever lies between was never seen.
                let first = self.around.desks.first().map_or(key, |d| d.key);
                self.around.targets.resize((key - first) as usize, Target::Desktop { id: None, desk: usize::MAX });
                self.around.targets.push(Target::Desktop { id: Some(id), desk });
            }
            Answer::Removed(key, heir) => {
                let was_here = self.mission.current() == key;
                self.mission.remove_desk(key, Some(heir), text);
                if was_here {
                    // Windows has gone to the one beside it, with all that was here.
                    self.close(None);
                }
            }
            Answer::Sent(window, key) => {
                self.mission.send(window, key);
                self.thumbs.retain(|t| t.0 != window);
            }
        }
        true
    }

    /// Takes windows out of the overview. Returns whether there were any.
    fn leave_out(&mut self, gone: impl Fn(HWND) -> bool) -> bool {
        let lost: Vec<isize> = self.thumbs.iter().map(|t| t.0).filter(|id| gone(HWND(*id as *mut _))).collect();
        self.thumbs.retain(|t| !lost.contains(&t.0));
        lost.iter().for_each(|id| self.mission.remove(*id));
        !lost.is_empty()
    }

    /// Puts every thumbnail where its window is now. Returns whether one could not be placed: it is left out.
    fn place(&mut self) -> bool {
        let (k, whole) = (self.view.k, self.whole());
        // The one in the hand lies above the strip.
        let carried = self.mission.carried().filter(|_| self.pictures.is_some());
        let mut lost: Vec<isize> = Vec::new();
        for (id, r) in self.mission.places() {
            let solid = if carried == Some(id) { 0.0 } else { 1.0 };
            if !self.thumbs.iter().find(|t| t.0 == id).is_some_and(|t| t.1.put_within(pixels(r, k), whole, solid)) {
                lost.push(id);
            }
        }
        for (t, r) in &self.veil {
            t.put_within(*r, whole, self.mission.veil());
        }
        !lost.is_empty() && self.leave_out(|h| lost.contains(&(h.0 as isize)))
    }

    fn show_strip(&mut self, text: &mut Text) {
        let k = self.view.k;
        let rows = ((self.mission.strip_seen() * k).ceil() as i32).min(self.strip_canvas.h);
        if rows <= 0 {
            self.cross.hide();
            return self.strip.hide();
        }
        self.mission.paint_strip(&mut self.strip_canvas, text, &self.sheet, self.paper.as_ref(), k);
        self.strip.show_rows(&self.strip_canvas, self.view.area.left, self.view.area.top, 0, rows);
        put_under(self.strip.hwnd, self.dock);
        if let Some(p) = &self.pictures {
            p.level(self.dock);
        }
    }

    /// The live part of the strip and the cross above it.
    fn show_pictures(&mut self) {
        if let Some(p) = &mut self.pictures {
            p.show(&self.mission.lives());
        }
        match self.mission.cross() {
            Some((_, (x, y))) => {
                let side = (2.0 * CROSS_ROOM * self.view.k).round() as i32;
                let mut c = Canvas::new(side, side);
                mission::paint_cross(&mut c, self.view.k);
                self.view.show(&mut self.cross, &c, x - CROSS_ROOM, y - CROSS_ROOM);
                put_under(self.cross.hwnd, self.dock);
            }
            None => self.cross.hide(),
        }
    }
}

/// A picture of ours that is only there for thumbnails: a window that nobody ever sees.
pub(super) struct Source(HWND);

impl Source {
    pub fn new(c: &Canvas) -> Option<Source> {
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, window::CLASS, w!("Orchard Picture"), WS_POPUP, 0, 0, c.w, c.h, None, None, Some(instance.into()), None).ok()?;
            let s = Source(h);
            let on = TRUE;
            DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast(), size_of::<BOOL>() as u32).ok()?;
            let _ = ShowWindow(h, SW_SHOWNA);
            on_stage(h, |dc| {
                let _ = put_pixels(dc, c.w, c.h, &c.px);
            });
            Some(s)
        }
    }

    pub fn id(&self) -> isize {
        self.0.0 as isize
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn put_pixels(dc: HDC, w: i32, h: i32, px: &[[u8; 4]]) -> bool {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    unsafe { SetDIBitsToDevice(dc, 0, 0, w as u32, h as u32, 0, 0, 0, h as u32, px.as_ptr().cast(), &info, DIB_RGB_COLORS) != 0 }
}

fn blacken(stage: HWND, (w, h): (i32, i32)) {
    on_stage(stage, |dc| unsafe {
        FillRect(dc, &RECT { left: 0, top: 0, right: w, bottom: h }, HBRUSH(GetStockObject(BLACK_BRUSH).0));
    });
}

/// A layer that lies on the stage. The stage alone receives the clicks.
pub(super) fn over_the_stage() -> windows::core::Result<Layer> {
    Layer::new(w!("Orchard Overview")).inspect(Layer::let_clicks_through)
}

/// The blue frame around a window of the overview, and its name.
pub(super) struct Light {
    ring: [Layer; 4],
    caption: Layer,
}

impl Light {
    pub fn new() -> windows::core::Result<Light> {
        Ok(Light { ring: [over_the_stage()?, over_the_stage()?, over_the_stage()?, over_the_stage()?], caption: over_the_stage()? })
    }

    fn hide(&mut self) {
        self.ring.iter_mut().for_each(Layer::hide);
        self.caption.hide();
    }

    /// Everything stays under `above`.
    pub fn show(&mut self, view: View, lit: Option<Rect>, caption: Option<Caption>, above: HWND, text: &mut Text, dark: bool) {
        let k = view.k;
        match lit.map(|r| pixels(r, k)) {
            Some(r) => {
                for (layer, part) in self.ring.iter_mut().zip(mission::ring(r, k)) {
                    let mut c = Canvas::new(part.w as i32, part.h as i32);
                    mission::paint_ring(&mut c, part, r, k);
                    layer.show(&c, view.area.left + part.x as i32, view.area.top + part.y as i32);
                    put_under(layer.hwnd, above);
                }
            }
            None => self.ring.iter_mut().for_each(Layer::hide),
        }
        match caption {
            Some(caption) => {
                let win = caption.window();
                let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
                caption.paint(&mut c, text, dark, k);
                view.show(&mut self.caption, &c, win.x, win.y);
                put_under(self.caption.hwnd, above);
            }
            None => self.caption.hide(),
        }
    }
}

/// A window that has just been shown is above everything: this puts it back under another one.
pub(super) fn put_under(h: HWND, above: HWND) {
    let _ = unsafe { SetWindowPos(h, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// The window that covers the display.
pub(super) struct Stage {
    pub hwnd: HWND,
}

impl Stage {
    pub fn new(area: RECT, dock: HWND) -> windows::core::Result<Stage> {
        unsafe {
            // Browsers stop drawing, and with that their films, when something covers them. Tool windows do not count.
            let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let instance = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(ex, window::CLASS, w!("Orchard Overview"), WS_POPUP, area.left, area.top, area.right - area.left, area.bottom - area.top, None, None, Some(instance.into()), None)?;
            let stage = Stage { hwnd };
            // Cloaked it is there for Windows and can be drawn on, but nobody sees it before everything is in its place.
            let on = TRUE;
            for what in [DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED] {
                DwmSetWindowAttribute(hwnd, what, (&raw const on).cast(), size_of::<BOOL>() as u32)?;
            }
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            // Only now: showing it brings it to the top.
            put_under(hwnd, dock);
            Ok(stage)
        }
    }

    pub fn reveal(&self) {
        let off = FALSE;
        let _ = unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_CLOAK, (&raw const off).cast(), size_of::<BOOL>() as u32) };
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// A live picture of a window that Windows draws on the stage.
pub(super) struct Thumb {
    id: isize,
    source: isize,
    /// Only a part of it was shown once: from then on Windows has to be told which part it is.
    cut: Cell<bool>,
}

impl Thumb {
    pub fn new(stage: HWND, window: isize) -> Option<Thumb> {
        unsafe { DwmRegisterThumbnail(stage, HWND(window as *mut _)) }.ok().map(|id| Thumb { id, source: window, cut: Cell::new(false) })
    }

    /// Puts it somewhere on its stage, in pixels, and shows only what lies within `clip`, which has to be on the stage:
    /// Windows loses its way with what reaches beyond. Returns whether it still has it.
    pub fn put_within(&self, r: Rect, clip: Rect, solid: f32) -> bool {
        let part = Rect::new(r.x.max(clip.x), r.y.max(clip.y), 0.0, 0.0);
        let part = Rect { w: r.right().min(clip.right()) - part.x, h: r.bottom().min(clip.bottom()) - part.y, ..part };
        let seen = part.w >= 1.0 && part.h >= 1.0 && solid > 0.0;
        let place = |r: Rect| RECT { left: r.x.round() as i32, top: r.y.round() as i32, right: r.right().round() as i32, bottom: r.bottom().round() as i32 };
        let mut p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: seen.into(), ..Default::default() };
        if seen {
            p.dwFlags |= DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY;
            (p.rcDestination, p.opacity) = (place(part), (solid.min(1.0) * 255.0).round() as u8);
            self.cut.set(self.cut.get() || part != r);
            if self.cut.get() {
                let Ok(size) = (unsafe { DwmQueryThumbnailSourceSize(self.id) }) else { return false };
                let (kx, ky) = (size.cx as f32 / r.w.max(1.0), size.cy as f32 / r.h.max(1.0));
                // It is as large as what is seen of the window, but its parts count from the corner of the invisible border.
                let (x, y) = border_of(HWND(self.source as *mut _));
                p.dwFlags |= DWM_TNP_RECTSOURCE;
                p.rcSource = place(Rect::new((part.x - r.x) * kx + x, (part.y - r.y) * ky + y, part.w * kx, part.h * ky));
            }
        }
        unsafe { DwmUpdateThumbnailProperties(self.id, &p) }.is_ok()
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

/// What can be seen of a window: without the invisible edges by which it can be made larger. Its thumbnail shows just
/// that.
pub(super) fn frame_of(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe {
        let known = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_ok();
        (known || GetWindowRect(h, &mut r).is_ok()).then_some(r).filter(|r| r.right > r.left && r.bottom > r.top)
    }
}

/// How wide the invisible border of a window is at its left and at its upper edge.
fn border_of(h: HWND) -> (f32, f32) {
    let mut whole = RECT::default();
    match (unsafe { GetWindowRect(h, &mut whole) }, frame_of(h)) {
        (Ok(()), Some(seen)) => ((seen.left - whole.left).max(0) as f32, (seen.top - whole.top).max(0) as f32),
        _ => (0.0, 0.0),
    }
}

/// The whole pixels nearest to a place in points.
pub(super) fn pixels(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    Rect::new(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

/// The windows on a display, the one in front first.
pub(super) fn windows_here(s: &Snapshot, view: View) -> Vec<mission::Window> {
    let known: HashMap<isize, &str> = s.apps.iter().flat_map(|a| a.windows.iter().map(|w| (w.hwnd, a.id.as_str()))).collect();
    let mut all = Vec::new();
    for w in apps::stacked(false).into_iter().filter(|w| !w.minimized) {
        let h = HWND(w.hwnd as *mut _);
        let Some(r) = frame_of(h).filter(|_| view.has(h)) else { continue };
        let icon = known.get(&w.hwnd).and_then(|id| s.looks.get(*id)).and_then(|l| l.icon.clone());
        all.push(mission::Window { id: w.hwnd, home: view.within(r), title: w.title, icon });
    }
    all
}

/// Finds out, on a thread of its own, everything that takes longer than a frame. It draws the desktop on the stage first.
fn explore(stage: isize, view: View, tell: Sender<Found>) {
    std::thread::spawn(move || {
        let paper = draw_desktop(HWND(stage as *mut _), view.area, || {
            let _ = tell.send(Found::Drawn);
        });
        let _ = tell.send(Found::Paper(paper));
    });
}

/// Width of the small copy of the desktop, in pixels.
const SMALL: i32 = 640;

/// Draws the picture of the desktop on the stage, as sharp as it is, tells that it is there, and returns a small copy.
pub(super) fn draw_desktop(stage: HWND, area: RECT, drawn: impl Fn()) -> Bitmap {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    let small = (SMALL.min(w), (SMALL.min(w) * h / w).max(1));
    let shown = desktop_windows().into_iter().find_map(|source| shot_of(source, stage, area, small, &drawn));
    shown.or_else(|| from_file(stage, (area.left, area.top), (w, h), small, &drawn)).unwrap_or_else(|| plain(stage, (w, h), &drawn))
}

/// The windows that may have the wallpaper on them. Which one it is depends on the version of Windows.
fn desktop_windows() -> Vec<HWND> {
    let mut all = Vec::new();
    unsafe {
        all.extend(FindWindowW(w!("Progman"), None));
        let mut last = None;
        while let Ok(h) = FindWindowExW(None, last, w!("WorkerW"), None) {
            if h.is_invalid() || all.len() > 64 {
                break;
            }
            all.push(h);
            last = Some(h);
        }
        all.retain(|&h| IsWindowVisible(h).as_bool());
    }
    all
}

/// A bitmap of the size asked for that can be drawn on.
struct Board {
    dc: HDC,
    bitmap: HBITMAP,
}

impl Board {
    fn new(w: i32, h: i32) -> Option<Board> {
        unsafe {
            let screen = GetDC(None);
            let (dc, bitmap) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            ReleaseDC(None, screen);
            SelectObject(dc, bitmap.into());
            let board = Board { dc, bitmap };
            (!board.bitmap.is_invalid()).then_some(board)
        }
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// What a window of the shell shows on a display. `None` when there is nothing on it.
fn shot_of(source: HWND, stage: HWND, area: RECT, small: (i32, i32), drawn: &impl Fn()) -> Option<Bitmap> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(source, &mut r).ok()?;
        // It lies behind all displays.
        let (x, y, w, h) = (area.left - r.left, area.top - r.top, area.right - area.left, area.bottom - area.top);
        if x < 0 || y < 0 || r.right < area.right || r.bottom < area.bottom {
            return None;
        }
        let whole = Board::new(x + w, y + h)?;
        // `PW_RENDERFULLCONTENT`: also what is not drawn with GDI.
        if !PrintWindow(source, whole.dc, PRINT_WINDOW_FLAGS(2)).as_bool() {
            return None;
        }
        let copy = |(cw, ch): (i32, i32), mode| -> Option<Vec<[u8; 4]>> {
            let board = Board::new(cw, ch)?;
            SetStretchBltMode(board.dc, mode);
            StretchBlt(board.dc, 0, 0, cw, ch, Some(whole.dc), x, y, w, h, SRCCOPY).ok().ok()?;
            let mut px = vec![[0u8; 4]; (cw * ch) as usize];
            window::read_bitmap(board.dc, board.bitmap, cw, ch, &mut px).then_some(px)
        };
        // A window that says yes and draws nothing leaves everything black.
        if copy((64, 36), COLORONCOLOR)?.iter().all(|p| p[..3] == [0, 0, 0]) {
            return None;
        }
        on_stage(stage, |dc| {
            let _ = BitBlt(dc, 0, 0, w, h, Some(whole.dc), x, y, SRCCOPY);
        });
        drawn();
        // The stage is drawn: from here on there is no way back to another source.
        let mut px = copy(small, HALFTONE).unwrap_or_else(|| vec![[128; 4]; (small.0 * small.1) as usize]);
        px.iter_mut().for_each(|p| p[3] = 255);
        Some(Bitmap::new(small.0 as usize, small.1 as usize, px))
    }
}

/// Draws on the stage, if it is still there.
fn on_stage(stage: HWND, draw: impl FnOnce(HDC)) {
    unsafe {
        if IsWindow(Some(stage)).as_bool() && apps::class_of(stage) == "OrchardLayer" {
            let dc = GetDC(Some(stage));
            if !dc.is_invalid() {
                draw(dc);
                let _ = GdiFlush();
                ReleaseDC(Some(stage), dc);
            }
        }
    }
}

/// The wallpaper from its file, when no window has it.
fn from_file(stage: HWND, at: (i32, i32), (w, h): (i32, i32), small: (i32, i32), drawn: &impl Fn()) -> Option<Bitmap> {
    let picture = image::ImageReader::open(system::wallpaper_at(at).0?).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let p = picture.resize_to_fill(w as u32, h as u32, image::imageops::FilterType::Triangle).to_rgb8();
    let px: Vec<[u8; 4]> = p.pixels().map(|p| [p[2], p[1], p[0], 255]).collect();
    on_stage(stage, |dc| {
        put_pixels(dc, w, h, &px);
    });
    drawn();
    let copy = image::imageops::thumbnail(&p, small.0 as u32, small.1 as u32);
    Some(Bitmap::new(small.0 as usize, small.1 as usize, copy.pixels().map(|p| [p[2], p[1], p[0], 255]).collect()))
}

/// Without any picture the desktop has one colour.
fn plain(stage: HWND, (w, h): (i32, i32), drawn: &impl Fn()) -> Bitmap {
    let c = unsafe { GetSysColor(COLOR_DESKTOP) };
    on_stage(stage, |dc| unsafe {
        let brush = CreateSolidBrush(COLORREF(c));
        FillRect(dc, &RECT { left: 0, top: 0, right: w, bottom: h }, brush);
        let _ = DeleteObject(brush.into());
    });
    drawn();
    Bitmap::new(16, 9, vec![[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]; 16 * 9])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_rounded_edge_by_edge() {
        // Two windows that touch at 125 % do so also as thumbnails.
        let (a, b) = (pixels(Rect::new(10.3, 0.0, 33.3, 20.0), 1.25), pixels(Rect::new(43.6, 0.0, 33.3, 20.0), 1.25));
        assert_eq!(a.right(), b.x);
        let r = RECT { left: 1, top: 40, right: 3839, bottom: 2037 };
        let view = View { area: RECT { left: 0, top: 0, right: 3840, bottom: 2160 }, k: 1.5 };
        let p = pixels(view.within(r), 1.5);
        assert_eq!((p.x, p.y, p.right(), p.bottom()), (1.0, 40.0, 3839.0, 2037.0), "it begins just where the window is");
    }

    #[test]
    fn a_late_answer_for_another_overview_does_nothing() {
        window::register();
        let (mut host, mut text) = (Host::default(), Text::new());
        let view = View { area: RECT { left: 0, top: 0, right: 600, bottom: 400 }, k: 1.0 };
        // It is never shown: its picture of the desktop is not waited for.
        let mut o = Overview::open(&mut host, &Snapshot::default(), view, 0, (0.0, 0.0, 600.0, 400.0), HWND_TOPMOST, &Backdrop::flat([120, 90, 70]), &mut text).unwrap();
        let here = o.mission.current();
        for late in [Answer::Removed(here, here + 1), Answer::Added(windows::core::GUID::from_u128(7)), Answer::Sent(1, here)] {
            assert!(!o.hear(late, &mut text));
        }
        assert!(!o.closing() && o.mission.desks().len() == 1 && o.mission.current() == here);
        // The one that was asked for it is heard.
        let targets = vec![Target::Desktop { id: None, desk: 0 }];
        assert!(o.hear(Answer::Around(o.turn, Around { desks: vec![Desk::default()], targets, current: 0, can: Can { change: true } }), &mut text));
        assert!(o.hear(Answer::Added(windows::core::GUID::from_u128(7)), &mut text) && o.mission.desks().len() == 2);
    }

    /// The strip with live pictures, a desktop in the hand and the way to another one, on a part of the desktop of 1200 by
    /// 750 pixels, for some seconds. The desktops are made up, and those of Windows stay as they are. With
    /// `ORCHARD_PICTURES=folder` it leaves pictures there:
    /// `cargo test --profile quick --lib -- --ignored --nocapture an_overview_of_a_part`
    #[test]
    #[ignore = "shows something for some seconds"]
    fn an_overview_of_a_part_of_the_desktop() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_QUIET_TIME, SHQueryUserNotificationState};
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let state = unsafe { SHQueryUserNotificationState() };
        assert!(state.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS || s == QUNS_QUIET_TIME), "something fills the display: try again later");
        window::register();
        let main = View::main().area;
        let view = View { area: RECT { left: main.right - 1240, top: main.bottom - 900, right: main.right - 40, bottom: main.bottom - 150 }, k: 1.0 };
        // Stand-ins for windows that nobody sees otherwise.
        let picture = |w: i32, h: i32, hue: [u8; 3]| {
            let px = (0..w * h).map(|i| if i / w < 24 { [240, 240, 240, 255] } else if (i / w) % 20 < 6 { [90, 60, 40, 255] } else { [hue[0], hue[1], hue[2], 255] }).collect();
            Source::new(&Canvas { w, h, px }).unwrap()
        };
        let (a, b, full) = (picture(600, 400, [250, 220, 200]), picture(500, 450, [200, 250, 210]), picture(1200, 750, [210, 200, 250]));
        let (mut host, mut text) = (Host::default(), Text::new());
        let snapshot = Snapshot::default();
        let mut o = Overview::open(&mut host, &snapshot, view, 0, (0.0, 0.0, 1200.0, 750.0), HWND_TOPMOST, &Backdrop::flat([120, 90, 70]), &mut text).unwrap();
        // What the shell says about the real desktops is not for this one.
        o.turn = 0;
        let sheet = |s: &Source, x: f32, y: f32, w: f32, h: f32| mission::Sheet { window: s.id(), rect: Rect::new(x / 1200.0, y / 750.0, w / 1200.0, h / 750.0), icon: None };
        let desk = |kind, name: Option<&str>, sheets| Desk { kind, name: name.map(Into::into), sheets, key: 0 };
        let desks = vec![
            desk(Kind::Desktop, None, vec![sheet(&a, 100.0, 60.0, 600.0, 400.0), sheet(&b, 800.0, 200.0, 500.0, 450.0)]),
            desk(Kind::Full, Some("Проигрыватель"), vec![sheet(&full, 0.0, 0.0, 1200.0, 750.0)]),
            desk(Kind::Desktop, None, vec![sheet(&b, 200.0, 100.0, 500.0, 450.0)]),
        ];
        let targets = vec![Target::Desktop { id: None, desk: 0 }, Target::Full { window: full.id(), desk: 0 }, Target::Desktop { id: None, desk: 1 }];
        o.hear(Answer::Around(0, Around { desks, targets, current: 0, can: Can { change: true } }), &mut text);
        let mut shown = Vec::new();
        let mut run = |o: &mut Overview, host: &mut Host, text: &mut Text, at: Option<(f32, f32)>, seconds: f32| {
            let (start, mut last, mut worst) = (Instant::now(), Instant::now(), 0f32);
            let mut going = true;
            while start.elapsed().as_secs_f32() < seconds && going {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                window::take_events();
                let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
                last = Instant::now();
                going = matches!(o.frame(host, at, false, dt, text, false), Step::Going);
                worst = worst.max(last.elapsed().as_secs_f32() * 1000.0);
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = unsafe { DwmFlush() };
            shown.push(window::capture(view.area.left, view.area.top, 1200, 750));
            println!("picture {}: a frame took {worst:.1} ms at worst", shown.len());
            going
        };
        run(&mut o, &mut host, &mut text, None, 0.9);
        run(&mut o, &mut host, &mut text, Some((600.0, 50.0)), 0.08);
        let at = o.mission.lives();
        assert!(!at.is_empty() && at.iter().all(|l| l.clip.bottom() <= o.mission.strip_bottom() + 0.1));
        run(&mut o, &mut host, &mut text, Some((740.0, 90.0)), 0.6);
        assert!(o.mission.cross().is_some());
        o.press((740.0, 90.0));
        run(&mut o, &mut host, &mut text, Some((741.0, 90.0)), 0.1);
        for i in 0..12 {
            run(&mut o, &mut host, &mut text, Some((740.0 - 20.0 * i as f32, 90.0)), 0.03);
        }
        // Nothing is let go: that would be told to the shell. The way to what fills the display begins instead.
        o.mission.depart();
        o.mission.reopen();
        let key = o.mission.desks().iter().find(|d| d.kind == Kind::Full).unwrap().key;
        o.go(&mut host, key);
        assert!(o.leads_to_full());
        run(&mut o, &mut host, &mut text, None, 0.2);
        assert!(!run(&mut o, &mut host, &mut text, None, 2.0), "it ends by itself");
        drop(o);
        if let Some(to) = std::env::var_os("ORCHARD_PICTURES") {
            for (i, px) in shown.iter().enumerate() {
                let rgb: Vec<u8> = px.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
                let _ = image::save_buffer(std::path::Path::new(&to).join(format!("overview-{i}.png")), &rgb, 1200, 750, image::ColorType::Rgb8);
            }
        }
    }

    /// What an overview would find on this computer, and how long the parts take. Nothing is shown:
    /// `cargo test --profile quick --lib -- --ignored --nocapture what_an_overview_finds`
    #[test]
    #[ignore = "needs a real desktop"]
    fn what_an_overview_finds() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        let ms = |t: Instant| t.elapsed().as_secs_f32() * 1000.0;
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            }
        window::register();
        let view = View::main();
        let (screen, k, size) = (view.size(), view.k, view.points());
        let t = Instant::now();
        let all = windows_here(&Snapshot::default(), view);
        println!("{} windows on the main display of {screen:?} at {k}, found in {:.2} ms", all.len(), ms(t));
        let ids: Vec<isize> = all.iter().map(|w| w.id).collect();
        let t = Instant::now();
        let mut m = Mission::new(all, size, bar::HEIGHT, size.1 - 74.0);
        println!("laid out in {:.2} ms", ms(t));
        let behind = Backdrop::flat([90, 70, 60]);
        let t = Instant::now();
        let sheet = m.sheet(&behind, k);
        println!("the glass of the strip: {:.2} ms", ms(t));
        let t = Instant::now();
        let small = draw_desktop(HWND::default(), view.area, || println!("the desktop is ready to be drawn after {:.1} ms", ms(t)));
        let mut colours: Vec<[u8; 4]> = small.full().px.clone();
        colours.sort_unstable();
        colours.dedup();
        println!("and its small copy, of {} colours, after {:.1} ms", colours.len(), ms(t));
        let mut text = Text::new();
        m.set_desks(vec![Desk::default(), Desk::default()], 0, Can::default(), &mut text);
        // A window that is never shown takes thumbnails as well.
        let host = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, window::CLASS, w!("Orchard Test"), WS_POPUP, 0, 0, 10, 10, None, None, None, None) }.unwrap();
        let t = Instant::now();
        let thumbs: Vec<Thumb> = ids.iter().filter_map(|&id| Thumb::new(host, id)).collect();
        println!("{} thumbnails registered in {:.2} ms", thumbs.len(), ms(t));
        let mut canvas = Canvas::new(screen.0, (m.strip_room() * k).ceil() as i32);
        let mut worst = [0f32; 2];
        for frame in 0..60 {
            m.step(1.0 / 144.0);
            let t = Instant::now();
            assert!(m.places().zip(&thumbs).all(|((_, r), t)| t.put_within(pixels(r, k), Rect::new(0.0, 0.0, screen.0 as f32, screen.1 as f32), 1.0)));
            worst[0] = worst[0].max(ms(t));
            let t = Instant::now();
            m.paint_strip(&mut canvas, &mut text, &sheet, Some(&small), k);
            // The first ones make the letters.
            if frame > 4 {
                worst[1] = worst[1].max(ms(t));
            }
        }
        println!("while the windows part, at worst: thumbnails {:.2} ms, strip {:.2} ms", worst[0], worst[1]);
        m.point(Some((size.0 * 0.5, 30.0)));
        worst = [0.0; 2];
        for _ in 0..60 {
            m.step(1.0 / 144.0);
            let t = Instant::now();
            m.paint_strip(&mut canvas, &mut text, &sheet, Some(&small), k);
            worst[0] = worst[0].max(ms(t));
            worst[1] += ms(t) / 60.0;
        }
        println!("while the strip unfolds: {:.2} ms on average, {:.2} ms at worst", worst[1], worst[0]);
        let r = pixels(Rect::new(18.0, 105.0, size.0 * 0.8, size.1 * 0.7), k);
        let t = Instant::now();
        for part in mission::ring(r, k) {
            mission::paint_ring(&mut Canvas::new(part.w as i32, part.h as i32), part, r, k);
        }
        println!("the frame around a large window: {:.2} ms", ms(t));
        drop(thumbs);
        let _ = unsafe { DestroyWindow(host) };
    }
}
