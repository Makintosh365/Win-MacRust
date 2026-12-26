//! The fan or the grid over a folder in the Dock: its window, and what a click on it does.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
use windows::core::w;

use super::carry::{Carry, START};
use super::drop::{Transfer, fit, into_folder};
use super::finder::clip::{self, Carried, Delivery};
use super::window::{self, Input, Layer};
use super::{Desk, held, shelf, trace};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::Backdrop;
use crate::ui::bar;
#[cfg(test)]
use crate::ui::finder::Job;
use crate::ui::side::Side;
use crate::ui::spread::{Card, Fan, Grid, Hit, IN_SIGHT};
use crate::ui::stack::{Shelf, Sort, Thing, View};

enum Spread {
    Fan(Box<Fan>),
    /// The one in front last. The others are on their way out.
    Grids(Vec<Grid>),
}

pub struct Open {
    pub key: String,
    sort: Sort,
    /// The folder that is shown, after all those it was reached through.
    way: Vec<PathBuf>,
    spread: Spread,
    /// A folder whose contents have been asked for, and the place it comes out of.
    next: Option<(PathBuf, (f32, f32))>,
    down: Option<Hit>,
    /// Where the button went down on a thing, and that thing, until it is clear whether it is dragged.
    grab: Option<((f32, f32), PathBuf)>,
    /// A thing on its way out of here, and how long the pointer has been outside with it.
    carry: Option<(Carry, f32)>,
    closing: bool,
    layer: Layer,
    canvas: Canvas,
    /// The rows of it on which there was anything the last time.
    rows: (i32, i32),
    window: Rect,
    drawn: bool,
    /// It has been wide open: from then on the chevron stays until it closes.
    whole: bool,
}

/// So long the sheet stays open behind something that is carried out of it, in seconds.
const BEHIND: f32 = 0.18;

impl Drop for Open {
    fn drop(&mut self) {
        clip::refuse(self.layer.hwnd);
    }
}

/// What letting go of files over a sheet comes to: over a folder on it they go into that, elsewhere into the one that is
/// shown, unless they are there already.
fn job_on(files: &[PathBuf], here: &Path, under: Option<&Thing>, copy: bool, shift: bool) -> Option<Transfer> {
    let into = under.filter(|t| t.folder).map_or(here, |t| &t.path);
    let there = |f: &PathBuf| f.parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(into));
    (!files.is_empty() && fit(files, into) && !files.iter().any(there)).then(|| into_folder(files, into.into(), copy, shift))
}

impl Open {
    fn thing(&self, i: usize) -> Option<&Thing> {
        match &self.spread {
            Spread::Fan(f) => f.thing(i),
            Spread::Grids(all) => all.last()?.thing(i),
        }
    }

    fn front(&self) -> Option<&Grid> {
        if let Spread::Grids(all) = &self.spread { all.last() } else { None }
    }

    fn hit(&self, (x, y): (f32, f32)) -> Option<Hit> {
        match &self.spread {
            Spread::Fan(f) => f.hit(x, y),
            Spread::Grids(all) => all.last()?.hit(x, y),
        }
    }

    fn press(&mut self, hit: Option<Hit>) {
        let changed = match &mut self.spread {
            Spread::Fan(f) => f.press(hit),
            Spread::Grids(all) => all.last_mut().is_some_and(|g| g.press(hit)),
        };
        self.drawn &= !changed;
    }

    fn close(&mut self) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        self.next = None;
        match &mut self.spread {
            Spread::Fan(f) => f.close(),
            Spread::Grids(all) => all.iter_mut().for_each(|g| g.close(None)),
        }
        self.layer.let_clicks_through();
    }

    /// How far it is open.
    fn part(&self) -> f32 {
        match &self.spread {
            Spread::Fan(f) => f.part(),
            Spread::Grids(_) if self.whole && !self.closing => 1.0,
            Spread::Grids(all) => all.last().map_or(0.0, Grid::part),
        }
    }

    fn gone(&self) -> bool {
        match &self.spread {
            Spread::Fan(f) => f.gone(),
            Spread::Grids(all) => all.iter().all(Grid::gone),
        }
    }

    /// The pictures that can be seen now and have not come yet.
    fn missing(&self) -> Vec<PathBuf> {
        match &self.spread {
            Spread::Fan(f) => f.missing(),
            Spread::Grids(all) => all.last().map_or(Vec::new(), Grid::missing),
        }
    }
}

/// What the screen shows in a rectangle of the display that begins at `origin`, blurred for glass.
fn behind(win: Rect, origin: (i32, i32), k: f32) -> Backdrop {
    let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
    let began = std::time::Instant::now();
    let shot = window::capture((win.x * k).round() as i32 + origin.0, (win.y * k).round() as i32 + origin.1, w, h);
    trace::note("sheet of a folder: a photograph of the screen", began);
    Backdrop::new(w as usize, h as usize, &shot, 14.0 * k)
}

impl Desk {
    /// The icon of a folder or a file next to the bin was clicked.
    pub(super) fn open_shelf(&mut self, key: &str) {
        let Some(s) = self.shelf.find(key).cloned() else { return };
        if !self.shelf.is_folder(&s.path) {
            return self.open_file(&s.path);
        }
        if s.view == View::List {
            return self.open_list(&s);
        }
        // What is in it was asked for when the pointer came; the answer may still be on its way.
        if self.shelf.inside.contains_key(&s.path) {
            self.spread_out(&s);
        } else {
            self.shelf.wanted = Some(key.into());
            self.read_shelf(&s.path, s.sort);
        }
    }

    pub(super) fn read_shelf(&self, path: &Path, sort: Sort) {
        let _ = self.shelf.ask.send(shelf::Ask::Read(path.into(), sort));
    }

    fn cards(&self, path: &Path) -> Vec<Card> {
        let things = self.shelf.inside.get(path).cloned().unwrap_or_default();
        things.into_iter().map(|t| Card { picture: self.shelf.pictures.get(&t.path).cloned(), thing: t }).collect()
    }

    fn grid(&self, path: &Path, title: String, inner: bool, root: (f32, f32)) -> Grid {
        let (cards, top, free, dark) = (self.cards(path), bar::HEIGHT + 6.0, self.dock.leaves(), self.snapshot.dark);
        match self.dock.side() {
            Side::Bottom => Grid::new(title, cards, root, free.3, top, free.2, inner, dark),
            side => Grid::beside(title, cards, root, side, free, top, inner, dark),
        }
    }

    fn spread_out(&mut self, s: &Shelf) {
        self.shelf.wanted = None;
        let began = std::time::Instant::now();
        let view = s.view.settled(self.shelf.inside.get(&s.path).map_or(0, Vec::len)).placed(self.shelf.upright);
        let key = s.key();
        self.clear_the_screen();
        // The name over the icon must not be in the glass. The icons shrink meanwhile: the sheet stands above them.
        self.dock.held = true;
        self.dock.step(0.001, None);
        self.dock.held = false;
        self.draw_dock();
        trace::note("sheet of a folder: 1 the Dock", began);
        let part = std::time::Instant::now();
        let _ = unsafe { DwmFlush() };
        trace::note("sheet of a folder: 2 on the display", part);
        let part = std::time::Instant::now();
        let Some(icon) = self.dock.icon_at_rest(&key) else { return };
        let (root, k) = ((icon.cx(), icon.cy()), self.k);
        let (spread, window) = if view == View::Fan {
            let mut f = Fan::new(self.cards(&s.path), root, self.dock.size, bar::HEIGHT + 6.0, self.snapshot.dark, &mut self.text);
            let win = f.window();
            f.dress(&mut self.text, &behind(win, self.origin, k), k);
            (Spread::Fan(Box::new(f)), win)
        } else {
            let mut g = self.grid(&s.path, self.shelf.name(s), false, root);
            let win = g.window();
            g.dress(&behind(win, self.origin, k));
            (Spread::Grids(vec![g]), win)
        };
        trace::note("sheet of a folder: 3 the glass", part);
        let Ok(layer) = Layer::new(w!("Orchard Stack")) else { return };
        self.watch_buttons();
        clip::accept(layer.hwnd);
        let open = Open { key, sort: s.sort, way: vec![s.path.clone()], spread, next: None, down: None, grab: None, carry: None, closing: false, layer, canvas: Canvas::new(1, 1), rows: (0, i32::MAX), window, drawn: false, whole: false };
        let _ = self.shelf.ask.send(shelf::Ask::Pictures(open.missing()));
        self.spread = Some(open);
        trace::note("sheet of a folder: from the click on", began);
    }

    pub(super) fn close_spread(&mut self) {
        self.shelf.wanted = None;
        if let Some(o) = &mut self.spread {
            o.close();
        }
    }

    /// Whether something is open over this icon and not on its way back.
    pub(super) fn is_spread(&self, key: &str) -> bool {
        self.spread.as_ref().is_some_and(|o| o.key == key && !o.closing)
    }

    pub(super) fn on_spread_wheel(&mut self, window: isize, notches: f32) {
        let Some(o) = self.spread.as_mut().filter(|o| o.layer.id() == window) else { return };
        if let Spread::Grids(all) = &mut o.spread
            && let Some(g) = all.last_mut()
        {
            g.wheel(notches);
            let _ = self.shelf.ask.send(shelf::Ask::Pictures(o.missing()));
        }
    }

    pub(super) fn owns_spread(&self, window: isize) -> bool {
        self.spread.as_ref().is_some_and(|o| o.layer.id() == window)
    }

    /// A folder was read: the one that was clicked, one on the grid, or one the pointer has come to.
    pub(super) fn spread_inside(&mut self, path: PathBuf, things: Option<Vec<Thing>>) {
        let there = things.is_some();
        self.shelf.inside.insert(path.clone(), things.unwrap_or_default());
        if let Some(s) = self.shelf.wanted.clone().and_then(|k| self.shelf.find(&k).cloned()).filter(|s| s.path == path) {
            // A folder that cannot be read says so itself, in a window of the finder.
            if there { self.spread_out(&s) } else { self.open_file(&path) }
        } else if self.spread.as_ref().is_some_and(|o| o.next.as_ref().is_some_and(|n| n.0 == path)) {
            self.enter(there);
        } else if self.spread.as_ref().is_some_and(|o| !o.closing && o.way.last() == Some(&path)) {
            self.renew_spread(&path);
        } else if self.spread.is_none() && !self.shelf.list.is_open() {
            // The first pictures are made ready before anybody clicks.
            let first: Vec<PathBuf> = self.shelf.inside[&path].iter().take(IN_SIGHT).map(|t| t.path.clone()).filter(|p| !self.shelf.pictures.contains_key(p)).collect();
            let _ = self.shelf.ask.send(shelf::Ask::Pictures(first));
        }
    }

    pub(super) fn spread_picture(&mut self, path: PathBuf, b: Arc<Bitmap>) {
        if let Some(o) = &mut self.spread {
            let new = match &mut o.spread {
                Spread::Fan(f) => f.set_picture(&path, &b),
                Spread::Grids(all) => all.iter_mut().fold(false, |any, g| g.set_picture(&path, &b) | any),
            };
            o.drawn &= !new;
        }
        // The list keeps small copies of its own.
        if !self.shelf.list.is_open() {
            self.shelf.pictures.insert(path, b);
        }
    }

    /// Goes on into a folder on the grid, whose contents are known now.
    fn enter(&mut self, there: bool) {
        let Some((path, place)) = self.spread.as_mut().and_then(|o| o.next.take()) else { return };
        if !there {
            self.close_spread();
            return self.open_file(&path);
        }
        let Some(root) = self.spread.as_ref().and_then(|o| self.dock.icon_at_rest(&o.key)).map(|r| (r.cx(), r.cy())) else { return };
        let mut g = self.grid(&path, crate::ui::stack::name_of(&path), true, root);
        g.grow_from(Some(place));
        self.lay_over(g, |old| old.give_way());
        if let Some(o) = &mut self.spread {
            o.way.push(path);
            let _ = self.shelf.ask.send(shelf::Ask::Pictures(o.missing()));
        }
    }

    /// Looks again at what is in the folder that is shown: something was carried out of it or into it.
    pub(super) fn reread_spread(&mut self) {
        if let Some(o) = self.spread.as_ref().filter(|o| !o.closing) {
            self.read_shelf(&o.way[o.way.len() - 1], o.sort);
        }
    }

    /// Shows what is in the folder now, if that is something else than before.
    fn renew_spread(&mut self, path: &Path) {
        let Some(o) = &self.spread else { return };
        let new = self.shelf.inside.get(path).map_or(&[][..], Vec::as_slice);
        if (0..new.len() + 1).all(|i| o.thing(i) == new.get(i)) {
            return;
        }
        // A fan of fewer or more things is another one: that opens with the next click.
        let Some(front) = o.front() else { return self.close_spread() };
        let (key, inner, title) = (o.key.clone(), o.way.len() > 1, front.title().to_string());
        let Some(root) = self.dock.icon_at_rest(&key).map(|r| (r.cx(), r.cy())) else { return };
        let mut g = self.grid(path, title, inner, root);
        g.grow_from(None);
        self.lay_over(g, |old| old.give_way());
        if let Some(o) = &self.spread {
            let _ = self.shelf.ask.send(shelf::Ask::Pictures(o.missing()));
        }
    }

    /// Files are carried over the sheet, from here or from anywhere else.
    pub(super) fn over_spread(&mut self, window: isize, what: Carried) {
        // Windows speaks of pixels of the desktop.
        let (what, at) = match what {
            Carried::Over { files, x, y, copy } => (Some((files, copy, None)), self.point(x, y)),
            Carried::Dropped { files, x, y, action } => (Some((files, action == Delivery::Copy, Some(action))), self.point(x, y)),
            Carried::Away => (None, (0.0, 0.0)),
        };
        let Some(o) = self.spread.as_mut().filter(|o| o.layer.id() == window && !o.closing && o.next.is_none()) else { return };
        let Some((files, copy, action)) = what else {
            clip::set_takes(window, None);
            return o.press(None);
        };
        let hit = o.hit(at);
        let under = if let Some(Hit::Thing(i)) = hit { o.thing(i) } else { None };
        let into = under.is_some_and(|t| t.folder);
        let dropped = action.is_some();
        let job = o.way.last().filter(|_| hit.is_some()).and_then(|here| job_on(&files, here, under, copy, action == Some(Delivery::Move)));
        // A folder that takes them turns dark, as one in the Dock does.
        o.press(hit.filter(|_| into && job.is_some() && !dropped));
        clip::set_takes(window, job.as_ref().filter(|_| !dropped).map(Transfer::moves));
        if let Some(job) = job.filter(|j| action == Some(Delivery::transfer(j.moves()))) {
            self.work_on(job.job(&files));
        }
    }

    /// Follows something that is on its way out. Returns whether there is anything.
    fn run_carry(&mut self, at: (f32, f32), dt: f32) -> bool {
        let tell = self.dock_layer.id();
        let Some(o) = self.spread.as_mut().filter(|o| !o.closing) else { return false };
        if !held(VK_LBUTTON) && o.carry.is_none() {
            o.grab = None;
        }
        if let Some((_, path)) = o.grab.take_if(|g| (at.0 - g.0.0).hypot(at.1 - g.0.1) > START) {
            o.press(None);
            o.down = None;
            o.carry = Some((Carry::start(vec![path], tell), 0.0));
        }
        let outside = o.hit(at).is_none();
        let Some((carry, away)) = &mut o.carry else { return false };
        if carry.is_over() {
            o.carry = None;
            // What the button did meanwhile was not meant for the sheet.
            self.watch_buttons();
            self.reread_spread();
            return true;
        }
        // It would only be in the way of where the thing is to go. The things go on without it.
        *away = if outside { *away + dt } else { 0.0 };
        if *away > BEHIND {
            self.close_spread();
        }
        true
    }

    /// Goes back to the folder before this one.
    fn go_back(&mut self) {
        let Some(o) = self.spread.as_mut().filter(|o| o.way.len() > 1) else { return };
        let Some(from) = o.way.pop() else { return };
        let (Some(path), key, inner) = (o.way.last().cloned(), o.key.clone(), o.way.len() > 1) else { return };
        let Some(root) = self.dock.icon_at_rest(&key).map(|r| (r.cx(), r.cy())) else { return };
        let title = if inner { crate::ui::stack::name_of(&path) } else { self.shelf.find(&key).map_or_else(String::new, |s| self.shelf.name(s)) };
        let mut g = self.grid(&path, title, inner, root);
        g.grow_from(None);
        let place = g.place_of(&from).unwrap_or((g.rect.cx(), g.rect.cy()));
        self.lay_over(g, |old| old.close(Some(place)));
    }

    /// Puts another sheet in front of those that are there.
    fn lay_over(&mut self, mut new: Grid, part: impl FnOnce(&mut Grid)) {
        let (k, origin) = (self.k, self.origin);
        let Some(o) = &mut self.spread else { return };
        let Spread::Grids(all) = &mut o.spread else { return };
        // The old sheet must not be in the glass of the new one, and yet it has to stay on the screen.
        unsafe {
            let _ = SetWindowDisplayAffinity(o.layer.hwnd, WDA_EXCLUDEFROMCAPTURE);
            let _ = DwmFlush();
            new.dress(&behind(new.window(), origin, k));
            let _ = SetWindowDisplayAffinity(o.layer.hwnd, WDA_NONE);
        }
        if let Some(old) = all.last_mut() {
            old.press(None);
            part(old);
        }
        all.push(new);
        o.drawn = false;
    }

    fn act_on_spread(&mut self, hit: Hit) {
        let Some(o) = &mut self.spread else { return };
        let here = o.way.last().cloned().unwrap_or_default();
        let target = match hit {
            Hit::Sheet => return,
            Hit::Back => return self.go_back(),
            Hit::Finder => here,
            Hit::Thing(i) => {
                let Some(t) = o.thing(i).cloned() else { return };
                if t.folder && let Some(g) = o.front() {
                    let (place, sort) = (g.middle(i), o.sort);
                    o.next = Some((t.path.clone(), place));
                    return self.read_shelf(&t.path, sort);
                }
                t.path
            }
        };
        self.close_spread();
        self.open_file(&target);
    }

    /// Follows the pointer while a fan or a grid is open. Returns whether another frame is needed.
    pub(super) fn run_spread(&mut self, at: (f32, f32), dt: f32) -> bool {
        self.fetch_shelf(at);
        let Some(o) = &mut self.spread else { return false };
        let began = std::time::Instant::now();
        let moved = match &mut o.spread {
            Spread::Fan(f) => f.step(dt),
            Spread::Grids(all) => {
                let moved = all.iter_mut().fold(false, |any, g| g.step(dt) | any);
                let front = all.len().saturating_sub(1);
                let mut i = 0;
                all.retain(|g| {
                    i += 1;
                    i > front || !g.gone()
                });
                moved
            }
        };
        if o.gone() {
            self.spread = None;
            self.shelf.pictures.clear();
            // The next click is to find what is in the folder then.
            self.shelf.near = None;
            self.dock.set_opened(None);
            self.dock_dirty = true;
            return true;
        }
        let (k, corner) = (self.k, self.origin);
        if (moved || !o.drawn)
            && let Spread::Grids(all) = &mut o.spread
            && let [g] = all.as_mut_slice()
            && let win = g.window()
            && let Some(sheet) = g.at_rest(&mut self.text, k)
        {
            (o.window, o.drawn) = (win, true);
            o.layer.show(sheet, (win.x * k).round() as i32 + corner.0, (win.y * k).round() as i32 + corner.1);
            // The canvas did not get that: the next way begins with all of it.
            o.rows = (0, i32::MAX);
        } else if moved || !o.drawn {
            let win = match &o.spread {
                Spread::Fan(_) => o.window,
                Spread::Grids(all) => all.iter().map(Grid::window).reduce(Rect::union).unwrap_or(o.window),
            };
            let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            let new = (o.canvas.w, o.canvas.h) != (w, h) || o.window != win;
            if (o.canvas.w, o.canvas.h) != (w, h) {
                o.canvas = Canvas::new(w, h);
            }
            let mut rows = (0, h);
            match &mut o.spread {
                Spread::Fan(f) => f.paint(&mut o.canvas),
                Spread::Grids(all) => {
                    // On whole pixels, as the window is.
                    let origin = ((win.x * k).round() / k, (win.y * k).round() / k);
                    let now = all.iter().map(|g| g.rows(origin, k)).fold((h, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
                    let last = std::mem::replace(&mut o.rows, now);
                    if !new {
                        rows = (now.0.min(last.0).clamp(0, h), now.1.max(last.1).clamp(0, h));
                    }
                    o.canvas.px[(rows.0 * w) as usize..(rows.1 * w).max(rows.0 * w) as usize].fill([0; 4]);
                    all.iter_mut().for_each(|g| g.paint(&mut o.canvas, &mut self.text, origin, k));
                }
            }
            (o.window, o.drawn) = (win, true);
            o.layer.show_changed(&o.canvas, (win.x * k).round() as i32 + corner.0, (win.y * k).round() as i32 + corner.1, rows.0, rows.1 - rows.0);
        }
        if o.drawn && moved {
            trace::note("sheet of a folder: a picture", began);
        }
        o.whole |= o.part() > 0.9;
        let shown = (o.part() > 0.35).then(|| o.key.clone());
        if self.dock.opened() != shown.as_deref() {
            self.dock.set_opened(shown.as_deref());
            self.dock_dirty = true;
        }
        if !self.run_carry(at, dt) {
            self.click_on_spread(at);
        }
        true
    }

    fn click_on_spread(&mut self, at: (f32, f32)) {
        let on_dock = self.dock.hit(at.0, at.1).is_some();
        let now = (held(VK_LBUTTON), held(VK_RBUTTON));
        let before = std::mem::replace(&mut self.buttons, now);
        let Some(o) = self.spread.as_mut().filter(|o| !o.closing) else { return };
        let hit = o.hit(at);
        if held(VK_ESCAPE) {
            return self.close_spread();
        }
        if (now.0 && !before.0 || now.1 && !before.1) && hit.is_none() {
            // What a click on the Dock means the Dock knows itself.
            if !on_dock {
                self.close_spread();
            }
        } else if o.down.is_some() && (!now.0 || o.down != hit) {
            // Dragged off it, or let go somewhere else: then it is not meant.
            o.press(None);
            o.down = o.down.filter(|_| now.0);
        }
    }

    /// The mouse on the fan or the grid itself. A quick click may begin and end between two frames.
    pub(super) fn on_spread(&mut self, input: Input, at: (f32, f32)) {
        // While a folder is being read the old sheet is still there: another click on it would be meant for the new one.
        let Some(o) = self.spread.as_mut().filter(|o| !o.closing && o.next.is_none()) else { return };
        let hit = o.hit(at);
        match input {
            Input::LeftDown => {
                o.down = hit;
                o.press(hit);
                o.grab = if let Some(Hit::Thing(i)) = hit { o.thing(i).map(|t| (at, t.path.clone())) } else { None };
            }
            Input::LeftUp => {
                let down = o.down.take();
                o.grab = None;
                o.press(None);
                if let Some(h) = hit.filter(|h| Some(*h) == down) {
                    self.act_on_spread(h);
                }
                // It stays dark until it opens.
                if let Some(o) = self.spread.as_mut().filter(|o| o.next.is_some()) {
                    o.press(hit);
                }
            }
            _ => {}
        }
    }

    /// Asks what is in a folder as soon as the pointer is on its icon, so that a click finds it ready.
    fn fetch_shelf(&mut self, at: (f32, f32)) {
        let near = if self.spread.is_none() && self.menu.is_none() { self.dock.hit(at.0, at.1).map(|h| h.0.key.clone()).filter(|k| Shelf::is_key(k)) } else { return };
        if near == self.shelf.near {
            return;
        }
        self.shelf.near = near;
        if let Some(s) = self.shelf.near.as_ref().and_then(|k| self.shelf.find(k)).cloned() {
            self.shelf.inside.remove(&s.path);
            self.read_shelf(&s.path, s.sort);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_into_the_folder_they_are_let_go_over() {
        let thing = |path: &str, folder: bool| Thing { path: path.into(), name: "x".into(), folder };
        let here = Path::new("C:\\Загрузки");
        let own: Vec<PathBuf> = vec!["C:\\Загрузки\\а.txt".into()];
        let on = |files: &[PathBuf], under: Option<&Thing>, copy: bool| job_on(files, here, under, copy, false).map(|t| t.job(files));
        // Into a folder of the grid, but not into the one they are in, wherever on the sheet that is.
        let (inner, file) = (thing("C:\\Загрузки\\Папка", true), thing("C:\\Загрузки\\б.txt", false));
        assert_eq!(on(&own, Some(&inner), false), Some(Job::Move { files: own.clone(), into: inner.path.clone() }));
        assert_eq!(on(&own, Some(&inner), true), Some(Job::Copy { files: own.clone(), into: inner.path.clone() }));
        assert!(on(&own, Some(&file), false).is_none() && on(&own, None, false).is_none() && on(&own, None, true).is_none());
        // A folder never goes into itself.
        assert!(on(std::slice::from_ref(&inner.path), Some(&inner), false).is_none());
        // From elsewhere they come into the folder that is shown; from another disk as copies.
        let other: Vec<PathBuf> = vec!["C:\\x\\в.txt".into()];
        assert_eq!(on(&other, Some(&file), false), Some(Job::Move { files: other.clone(), into: here.into() }));
        let far: Vec<PathBuf> = vec!["D:\\г.txt".into()];
        assert_eq!(on(&far, None, false), Some(Job::Copy { files: far.clone(), into: here.into() }));
        assert!(on(&[], None, false).is_none());
    }
}
