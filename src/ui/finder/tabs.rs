//! Several folders in one window. The strip can stay open even with a single tab.
//!
//! No frame shows tabs in the Finder. The strip, its colours and how the light plate moves are those of the tabs that
//! macOS 26.5 gives to any program, taken from a recording of Ghostty (`docs/micro/tab-13` to `tab-36`), two pixels to a
//! point. The strip stands under the buttons, as it always did in the Finder. How it looks in the dark was chosen to go
//! with the rest.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;

/// How much lower the files begin once there are tabs, and the trough in that.
const STRIP: f32 = 36.0;
const TROUGH: f32 = 28.0;
/// From the trough to the round button behind it.
const GAP: f32 = 4.0;
/// Around the light plate.
const RIM: f32 = 2.0;
/// How long the strip takes to come and to go. This is not on the recording.
const UNROLL: f32 = 0.15;
/// The pace of the plate: it is there after 0.37 s, and most of the way after a third of that.
const SLIDE: f32 = 0.285;

/// What can be done with tabs. The numbers count them from the left.
#[derive(Clone, Debug, PartialEq)]
pub enum TabDo {
    New,
    /// What is chosen, or this folder, in a tab of its own.
    Chosen,
    Open(PathBuf),
    Close(usize),
    CloseOthers(usize),
    CloseRight(usize),
    /// Into a window of its own.
    Leave(usize),
    Next,
    Previous,
}

/// A tab that is not on view: all it takes to go on where it was left.
struct Tab {
    columns: Vec<Folder>,
    at: usize,
    pan: Scroll,
    unfolded: HashSet<PathBuf>,
    past: Vec<Stop>,
    future: Vec<Stop>,
    /// What was read last, to be seen until it is read again.
    lists: HashMap<PathBuf, List>,
    search: Search,
    view: View,
    order: Order,
}

pub(super) struct Tabs {
    /// All but the one on view, in their order, and the place of that one among them.
    rest: Vec<Tab>,
    pub at: usize,
    unrolled: Ramp,
    /// Where the light plate is, counted in tabs.
    plate: Spring,
    /// The tab on view is held at this distance from the left end of the trough.
    held: Option<f32>,
    /// The one that gave way to it last, and how far it still is from its place.
    aside: Option<(usize, Spring)>,
}

impl Tabs {
    pub fn new(shown: bool) -> Self {
        Tabs { rest: Vec::new(), at: 0, unrolled: Ramp::at(if shown { 1.0 } else { 0.0 }), plate: Spring::at(0.0), held: None, aside: None }
    }
}

impl Finder {
    pub fn tab_count(&self) -> usize {
        self.tabs.rest.len() + 1
    }

    fn parked(&self, i: usize) -> Option<&Tab> {
        match i.cmp(&self.tabs.at) {
            std::cmp::Ordering::Less => self.tabs.rest.get(i),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => self.tabs.rest.get(i - 1),
        }
    }

    pub fn tab_folder(&self, i: usize) -> &Path {
        self.parked(i).and_then(|t| t.columns.last()).map_or(self.folder(), |f| &f.path)
    }

    pub(super) fn tab_name(&self, i: usize) -> String {
        self.parked(i).map_or_else(|| self.title(), |t| self.name_in(&t.lists, self.tab_folder(i)))
    }

    /// The tab that shows a folder.
    pub fn tab_with(&self, folder: &Path) -> Option<usize> {
        (0..self.tab_count()).find(|i| self.tab_folder(*i) == folder)
    }

    // ---- from one to another

    /// Puts the tab on view into `t`, and what was in there on view.
    fn exchange(&mut self, t: &mut Tab) {
        use std::mem::swap;
        self.pointer.soon = None;
        self.commit_rename();
        if self.searching() {
            self.acts.push(Act::Search(None));
        }
        let order = self.prefs.order;
        swap(&mut self.columns, &mut t.columns);
        swap(&mut self.at, &mut t.at);
        swap(&mut self.pan, &mut t.pan);
        swap(&mut self.unfolded, &mut t.unfolded);
        swap(&mut self.past, &mut t.past);
        swap(&mut self.future, &mut t.future);
        swap(&mut self.lists, &mut t.lists);
        swap(&mut self.search, &mut t.search);
        // The field belongs to the window: it goes on from where it is.
        swap(&mut self.search.width, &mut t.search.width);
        swap(&mut self.prefs.view, &mut t.view);
        swap(&mut self.prefs.order, &mut t.order);
        if self.prefs.order != order {
            self.acts.push(Act::Order(self.prefs.order));
        }
        (self.preview, self.want_preview, self.fresh) = (None, None, None);
        // Read again whatever it is: this tab has not heard of any change since it was left.
        self.watched.clear();
        self.sync();
        if self.searching() {
            self.acts.push(Act::Search(Some((self.folder().to_path_buf(), self.search.field.text()))));
        }
    }

    /// Opens a folder in a tab next to this one, and with `behind` stays here.
    pub fn new_tab(&mut self, path: &Path, behind: bool) {
        let mut t = Tab {
            columns: vec![Folder::new(path, COLUMN)],
            at: 0,
            pan: Scroll::default(),
            unfolded: HashSet::new(),
            past: Vec::new(),
            future: Vec::new(),
            lists: HashMap::new(),
            search: Search::default(),
            view: self.prefs.view,
            order: self.prefs.order,
        };
        if !behind {
            self.exchange(&mut t);
        }
        self.tabs.rest.insert(self.tabs.at, t);
        self.tabs.at += usize::from(!behind);
        self.dirty.tools = true;
    }

    pub fn select_tab(&mut self, i: usize) {
        let from = self.tabs.at;
        if i == from || i >= self.tab_count() {
            return;
        }
        let mut t = self.tabs.rest.remove(if i > from { i - 1 } else { i });
        self.exchange(&mut t);
        self.tabs.rest.insert(if from > i { from - 1 } else { from }, t);
        self.tabs.at = i;
    }

    /// Closes a tab; the last one takes the window along.
    pub fn close_tab(&mut self, i: usize) {
        let (at, n) = (self.tabs.at, self.tab_count());
        if n == 1 {
            return self.acts.push(Act::Close);
        }
        if i > at && i < n {
            self.tabs.rest.remove(i - 1);
        } else if i < at {
            self.tabs.rest.remove(i);
            // The plate stays with its tab.
            (self.tabs.at, self.tabs.plate) = (at - 1, Spring::at(self.tabs.plate.value - 1.0));
        } else if i == at {
            // The next one takes its place, or the one before it at the end.
            let next = at.min(n - 2);
            let mut t = self.tabs.rest.remove(next);
            self.exchange(&mut t);
            self.tabs.at = next;
        }
        self.tabs.aside = None;
        self.dirty.main = true;
        self.dirty.tools = true;
    }

    pub(super) fn run_tab(&mut self, what: TabDo) {
        let (at, n) = (self.tabs.at, self.tab_count());
        match what {
            TabDo::New => {
                let here = self.folder().to_path_buf();
                self.new_tab(&here, false);
            }
            TabDo::Open(p) => self.new_tab(&p, false),
            TabDo::Chosen => {
                let folders: Vec<PathBuf> = self.chosen().iter().filter(|e| e.folder).map(|e| e.path.clone()).collect();
                folders.iter().for_each(|p| self.new_tab(p, false));
            }
            TabDo::Close(i) => self.close_tab(i),
            TabDo::CloseRight(i) => (i + 1..n).rev().for_each(|j| self.close_tab(j)),
            TabDo::CloseOthers(i) => {
                self.select_tab(i);
                (0..n).rev().filter(|j| *j != i).for_each(|j| self.close_tab(j));
            }
            TabDo::Leave(i) if n > 1 => {
                self.acts.push(Act::NewWindow(self.tab_folder(i).to_path_buf()));
                self.close_tab(i);
            }
            TabDo::Leave(_) => {}
            TabDo::Next => self.select_tab((at + 1) % n),
            TabDo::Previous => self.select_tab((at + n - 1) % n),
        }
    }

    // ---- where they are

    /// The lower end of the part with the buttons and the tabs.
    pub(super) fn top(&self) -> f32 {
        TOOLS + STRIP * self.tabs.unrolled.value()
    }

    pub(super) fn has_strip(&self) -> bool {
        self.tabs.unrolled.even() > 0.0
    }

    pub(super) fn trough(&self) -> Rect {
        let x = self.left() + 8.5;
        // It comes out from under the buttons.
        let y = self.top() - STRIP;
        Rect::new(x, y, (self.prefs.size.0 - 8.0 - TROUGH - GAP - x).max(40.0), TROUGH)
    }

    pub(super) fn plus_rect(&self) -> Rect {
        let t = self.trough();
        Rect::new(t.right() + GAP, t.y, TROUGH, TROUGH)
    }

    /// The place of a tab, counted from the left. Those that move are between two.
    fn slot(&self, at: f32) -> Rect {
        let t = self.trough().grow(-RIM);
        let w = t.w / self.tab_count() as f32;
        Rect::new(t.x + at * w, t.y, w, t.h)
    }

    pub(super) fn plate_rect(&self) -> Rect {
        self.slot(self.tabs.plate.value)
    }

    pub(super) fn tab_rect(&self, i: usize) -> Rect {
        let off = self.tabs.aside.as_ref().filter(|a| a.0 == i).map_or(0.0, |a| a.1.value);
        match self.tabs.held {
            Some(_) if i == self.tabs.at => self.plate_rect(),
            _ => self.slot(i as f32 + off),
        }
    }

    pub(super) fn tab_cross(&self, i: usize) -> Rect {
        let r = self.tab_rect(i);
        Rect::new(r.x + 5.0, r.cy() - 8.0, 16.0, 16.0)
    }

    /// What is under the pointer in the strip.
    pub(super) fn tab_spot(&self, x: f32, y: f32) -> input::Spot {
        use input::Spot;
        if self.plus_rect().contains(x, y) {
            return Spot::NewTab;
        }
        match (0..self.tab_count()).find(|i| self.tab_rect(*i).grow(RIM).contains(x, y)) {
            // A tab that is hardly wider than its cross is chosen first and closed then.
            Some(i) if self.tab_cross(i).contains(x, y) && (i == self.tabs.at || self.tab_rect(i).w > 60.0) => Spot::TabCross(i),
            Some(i) => Spot::Tab(i),
            None => Spot::Handle,
        }
    }

    // ---- in the hand

    /// Moves the tab on view after the pointer; `grab` is where in the tab it is held.
    pub(super) fn drag_tab(&mut self, x: f32, grab: f32) {
        let (t, n) = (self.trough().grow(-RIM), self.tab_count());
        let w = t.w / n as f32;
        let held = (x - grab - t.x).clamp(0.0, t.w - w);
        self.tabs.held = Some(held);
        self.tabs.plate = Spring::at(held / w);
        let (from, to) = (self.tabs.at, (((held + w * 0.5) / w) as usize).min(n - 1));
        if to != from {
            // The others keep their order: only the place of this one among them is another.
            self.tabs.at = to;
            let gone = if to > from { (to - 1, 1.0) } else { (to + 1, -1.0) };
            self.tabs.aside = Some((gone.0, Spring::at(gone.1)));
        }
        self.dirty.tools = true;
    }

    pub(super) fn drop_tab(&mut self) {
        self.tabs.held = None;
        self.dirty.tools = true;
    }

    /// Moves the strip on. Returns whether the files have moved with it, and whether anything has.
    pub(super) fn step_tabs(&mut self, dt: f32) -> (bool, bool) {
        let t = &mut self.tabs;
        let rolls = t.unrolled.step(self.prefs.tab_bar || !t.rest.is_empty(), UNROLL, dt);
        let mut slides = false;
        if t.held.is_none() && t.plate.value != t.at as f32 {
            t.plate.step(t.at as f32, SLIDE, dt);
            slides = true;
        }
        if let Some((_, s)) = &mut t.aside {
            slides = true;
            if !s.step(0.0, SLIDE, dt) {
                t.aside = None;
            }
        }
        (rolls, rolls | slides)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plate_moves_as_on_the_recording() {
        // Frames 15 to 36: seconds since the first one and the left end of the plate, from 200 to 829 pixels. It had begun
        // to move a hundredth of a second before that frame.
        for (t, x) in [(0.017, 277.0), (0.117, 673.0), (0.200, 788.0), (0.317, 825.0), (0.367, 829.0)] {
            let mut s = Spring::at(0.0);
            s.step(1.0, SLIDE, t + 0.01);
            let seen = (x - 200.0) / 629.0;
            assert!((s.value - seen).abs() < 0.03, "{t}: {} and not {seen}", s.value);
        }
    }
}
