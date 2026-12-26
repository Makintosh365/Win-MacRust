//! What the mouse and the keys do.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::field::Step;
use super::scroll::Scroll;
use super::*;

/// How far the pointer has to go with the button held before files are carried.
const CARRY: f32 = 5.0;
/// A click on the name of something chosen starts renaming after this, unless it was the first half of a double click.
const HESITATE: f32 = 0.6;
/// Files are moved near the edge of a folder: it scrolls by this many points a second.
const DRIFT: f32 = 500.0;
/// The part of the window's edge that can be dragged.
const EDGE: f32 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    F2,
    F5,
    F11,
    /// A key with a letter, a digit or a sign on it, whatever the keyboard writes now.
    Char(char),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Mouse {
    pub x: f32,
    pub y: f32,
    /// 2 for the second press of a double click.
    pub clicks: u8,
    pub mods: Mods,
}

/// The edges of the window that are being dragged: -1 is left or top, 1 right or bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grip {
    pub x: i8,
    pub y: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Arrow,
    Text,
    /// Something that can be dragged to the side.
    Divider,
}

/// What can be pressed on the bar at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Back,
    Forward,
    Show(View),
    /// All views behind one button, where there is no room for three.
    Views,
    Sort,
    Refresh,
    NewFolder,
    Look,
    More,
    /// The three before it, folded into one.
    Rest,
    Search,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Setting(usize),
    Light(usize),
    Tool(Tool),
    Place(usize),
    Drive(usize),
    SideEdge,
    Head(Sort),
    /// The line to the left of a heading.
    HeadEdge(usize),
    /// A file: its column, its number and whether the pointer is on its name.
    File(usize, usize, bool),
    /// The little arrow in front of a folder in the list.
    Twist(usize),
    ColumnEdge(usize),
    Bar(usize),
    PanBar,
    Crumb(usize),
    /// The free part of the line with the path.
    Path,
    /// The field a name is typed into, or the one of the search or of the path.
    Field,
    /// Room without files, in a column.
    Blank(usize),
    Tab(usize),
    TabCross(usize),
    NewTab,
    /// The rest of the bar, by which the window can be moved.
    Handle,
    Nothing,
}

enum Press {
    Setting(usize),
    Spot(Spot),
    Side(f32),
    Column(usize, f32),
    Head(usize, f32),
    Bar(usize, f32),
    Pan(f32),
    File { column: usize, i: usize, x: f32, y: f32, was_chosen: bool, name: bool, mods: Mods },
    Band(Band),
    /// Where in the tab it is held, where the pointer was then, and whether it has gone far enough to move it.
    Tab { grab: f32, from: f32, moves: bool },
    Letters,
    Carried((f32, f32)),
}

/// A frame drawn with the mouse: everything it touches is chosen.
pub(super) struct Band {
    /// The corner it began at, in the folder and not on the window.
    from: (f32, f32),
    before: HashSet<PathBuf>,
}

#[derive(Default)]
pub(super) struct Pointer {
    pub x: f32,
    pub y: f32,
    pub over: Option<Spot>,
    down: Option<Press>,
    /// A name that will be edited soon.
    pub(super) soon: Option<(PathBuf, f32)>,
}

impl Pointer {
    pub fn waits(&self) -> bool {
        self.soon.is_some()
    }

    /// Whether the pointer is there and nothing is held.
    pub fn rests_on(&self, s: Spot) -> bool {
        self.over == Some(s) && self.down.is_none()
    }

    /// The tab something is held over.
    pub fn over_tab(&self) -> Option<usize> {
        if let Some(Spot::Tab(i) | Spot::TabCross(i)) = self.over { Some(i) } else { None }
    }

    /// The button that is held down with the pointer on it.
    pub fn pressed(&self) -> Option<Spot> {
        match &self.down {
            Some(Press::Spot(s)) if self.over == Some(*s) => Some(*s),
            _ => None,
        }
    }
}

impl Finder {
    /// The edge of the window under the pointer.
    pub fn grip(&self, x: f32, y: f32) -> Option<Grip> {
        let (w, h) = self.prefs.size;
        let side = |v: f32, end: f32, edge: f32| if v < edge { -1 } else if v >= end - edge { 1 } else { 0 };
        // Near a corner both edges are taken at once.
        let (nx, ny) = (side(x, w, EDGE), side(y, h, EDGE));
        let (cx, cy) = (side(x, w, 14.0), side(y, h, 14.0));
        match (nx, ny) {
            (0, 0) => None,
            (_, 0) => Some(Grip { x: nx, y: cy }),
            (0, _) => Some(Grip { x: cx, y: ny }),
            _ => Some(Grip { x: nx, y: ny }),
        }
    }

    pub fn cursor(&self, x: f32, y: f32) -> Cursor {
        match (&self.pointer.down, self.spot(x, y)) {
            (Some(Press::Side(_) | Press::Column(..) | Press::Head(..)), _) => Cursor::Divider,
            (Some(Press::Carried(_) | Press::Band(_)), _) => Cursor::Arrow,
            (_, Spot::SideEdge | Spot::ColumnEdge(_) | Spot::HeadEdge(_)) => Cursor::Divider,
            (_, Spot::Field | Spot::Path) => Cursor::Text,
            _ => Cursor::Arrow,
        }
    }

    pub(super) fn light_rect(&self, i: usize) -> Rect {
        Rect::new(LIGHTS.0 + i as f32 * LIGHT_STEP - LIGHT * 0.5, LIGHTS.1 - LIGHT * 0.5, LIGHT, LIGHT)
    }

    /// The bar of a scrolled folder: where it runs.
    pub(super) fn track(&self, column: usize) -> Rect {
        let b = self.body();
        let right = if self.shape() == View::Columns { self.column_rects()[column].right() } else { b.right() };
        Rect::new(right - 11.0, b.y + 3.0, 11.0, b.h - 6.0)
    }

    pub(super) fn pan_track(&self) -> Rect {
        let b = self.body();
        Rect::new(b.x + 4.0, b.bottom() - 11.0, b.w - 8.0, 11.0)
    }

    pub(super) fn spot(&self, x: f32, y: f32) -> Spot {
        if self.options.is_some() {
            return self.option_at(x, y).map_or(Spot::Nothing, Spot::Setting);
        }
        let h = self.prefs.size.1;
        let left = self.left();
        if let Some(i) = (0..3).find(|i| self.light_rect(*i).grow(3.0).contains(x, y)) {
            return Spot::Light(i);
        }
        if self.prefs.side_open && (x - left).abs() < 3.5 && y > TOOLS && y < h - INSET {
            return Spot::SideEdge;
        }
        if x < left {
            let place = self.place_at(x, y);
            return place.map_or(if y < TOOLS { Spot::Handle } else { Spot::Nothing }, Spot::Place);
        }
        if y < TOOLS {
            if self.search.open && self.search.place.at.contains(x, y) {
                return Spot::Field;
            }
            return self.tools().into_iter().find(|(_, r)| r.contains(x, y)).map_or(Spot::Handle, |(tool, _)| Spot::Tool(tool));
        }
        if y < self.top() {
            return self.tab_spot(x, y);
        }
        let b = self.body();
        if y >= b.bottom() {
            if self.path_rect().contains(x, y) && (self.address.is_some() || !self.brush.crumbs.iter().any(|(_, r)| r.contains(x, y))) {
                return if self.address.is_some() { Spot::Field } else { Spot::Path };
            }
            return self.brush.crumbs.iter().position(|(_, r)| r.contains(x, y)).map_or(Spot::Nothing, Spot::Crumb);
        }
        if self.shape() == View::List && y < b.y {
            let heads = self.head_rects();
            if let Some(i) = (1..heads.len()).find(|i| (x - heads[*i].1.x).abs() < 4.0) {
                return Spot::HeadEdge(i);
            }
            return heads.iter().find(|(_, r)| r.contains(x, y)).map_or(Spot::Nothing, |(s, _)| Spot::Head(*s));
        }
        if self.rename.as_ref().is_some_and(|r| r.place.at.contains(x, y)) {
            return Spot::Field;
        }
        if self.pan.light() > 0.3 && self.pan_track().contains(x, y) {
            return Spot::PanBar;
        }
        let column = match self.shape() {
            View::Columns => {
                let all = self.column_rects();
                if let Some(i) = all.iter().position(|r| (x - r.right()).abs() < 3.5) {
                    return Spot::ColumnEdge(i);
                }
                match all.iter().position(|r| r.contains(x, y)) {
                    Some(i) => i,
                    None => return Spot::Nothing,
                }
            }
            _ => self.columns.len() - 1,
        };
        if self.columns[column].scroll.light() > 0.3 && self.track(column).contains(x, y) && self.scroll_most(column) > 0.0 {
            return Spot::Bar(column);
        }
        if self.on_computer() {
            return self.cards().at(x, y).map_or(Spot::Blank(0), Spot::Drive);
        }
        self.file_at(column, x, y).unwrap_or(Spot::Blank(column))
    }

    fn file_at(&self, column: usize, x: f32, y: f32) -> Option<Spot> {
        if self.shape() == View::Gallery {
            let (main, details) = self.gallery();
            if main.contains(x, y) || details.is_some_and(|r| r.contains(x, y)) {
                if let [e] = self.chosen() {
                    let i = self.index_of(column, &e.path)?;
                    return Some(Spot::File(column, i, main.contains(x, y) && y >= main.bottom() - 26.0));
                }
                return Some(Spot::Nothing);
            }
        }
        if let Some(grid) = &self.free_grid {
            let g = self.metrics();
            let at = self.inside(x, y).1 / g.height;
            return grid.between(at, at).iter().filter_map(|&i| {
                let r = self.cell(column, i);
                let name = g.label(r).contains(x, y);
                (name || g.icon(r).grow(4.0).contains(x, y)).then_some((grid.depth(i), Spot::File(column, i, name)))
            }).max_by_key(|p| p.0).map(|p| p.1);
        }
        let first = self.cell(column, 0);
        let count = if self.shape() == View::Columns { self.list(&self.columns[column].path)?.len() } else { self.rows.len() };
        let (dx, dy) = (x - first.x, y - first.y);
        if dx < 0.0 || dy < 0.0 {
            return None;
        }
        let i = match self.shape() {
            View::Icons => {
                let (col, row) = ((dx / first.w) as usize, (dy / first.h) as usize);
                (col < self.per_row()).then_some(row * self.per_row() + col)?
            }
            View::Gallery => (dx / THUMB) as usize,
            _ => (dy / first.h) as usize,
        };
        if i >= count {
            return None;
        }
        let r = self.cell(column, i);
        if !r.contains(x, y) {
            return None;
        }
        match self.shape() {
            View::Icons => {
                let m = self.metrics();
                let icon = m.icon(r).grow(4.0).contains(x, y);
                let name = m.label(r).contains(x, y);
                (icon || name).then_some(Spot::File(column, i, name))
            }
            View::List => {
                let start = r.x + 8.5 + self.rows[i].depth as f32 * paint::STEP_IN;
                if self.rows[i].entry.folder && !self.searching() && (x - start).abs() < 9.0 {
                    return Some(Spot::Twist(i));
                }
                let name = x > start + 26.0 && x < self.head_rects()[0].1.right() - 20.0;
                Some(Spot::File(column, i, name))
            }
            View::Columns => Some(Spot::File(column, i, x > r.x + 26.0)),
            View::Gallery => Some(Spot::File(column, i, false)),
        }
    }

    // ---- the mouse

    /// The yellow button is held down: soon the window may fly into the Dock.
    pub fn holds_minimize(&self) -> bool {
        self.pointer.pressed() == Some(Spot::Light(1)) && !self.full
    }

    pub fn press(&mut self, m: Mouse) {
        (self.pointer.x, self.pointer.y) = (m.x, m.y);
        let spot = self.spot(m.x, m.y);
        self.pointer.over = Some(spot);
        self.pointer.soon = None;
        self.late = None;
        if self.options.is_some() {
            self.pointer.down = None;
            let panel = self.options_rect();
            if !panel.contains(m.x, m.y) || m.x > panel.right() - 36.0 && m.y < panel.y + 36.0 {
                self.toggle_options();
            } else if let Spot::Setting(i) = spot {
                self.options = Some(i);
                self.dirty.all = true;
                if self.controls()[i] == options::Control::Background {
                    self.pointer.down = Some(Press::Setting(i));
                    self.set_option(i, Some(m.x), 0);
                } else if self.controls()[i].scale().is_some() {
                    if m.x > options::track(self.option_row(i)).x - 8.0 {
                        self.pointer.down = Some(Press::Setting(i));
                        self.set_option(i, Some(m.x), 0);
                    }
                } else {
                    self.pointer.down = Some(Press::Spot(spot));
                }
            }
            return;
        }
        if self.rename.is_some() && spot != Spot::Field {
            self.commit_rename();
        }
        if spot != Spot::Field {
            self.end_address();
        }
        self.search.focus &= !matches!(spot, Spot::File(..) | Spot::Blank(_) | Spot::Twist(_));
        let down = match spot {
            Spot::SideEdge => Press::Side(m.x - self.side_width()),
            Spot::ColumnEdge(i) if m.clicks == 2 => {
                self.brush.fit = Some(i);
                self.dirty.main = true;
                return;
            }
            Spot::ColumnEdge(i) => Press::Column(i, m.x - self.columns[i].width),
            Spot::HeadEdge(i) => Press::Head(i, m.x + self.widths[i - 1]),
            Spot::Bar(i) => {
                let (b, track) = (self.body(), self.track(i));
                let (start, len) = self.columns[i].scroll.bar(b.h, self.scroll_most(i), track.h);
                let at = m.y - track.y - start;
                self.columns[i].scroll.held = true;
                Press::Bar(i, if (0.0..len).contains(&at) { at } else { len * 0.5 })
            }
            Spot::PanBar => {
                let (b, track) = (self.body(), self.pan_track());
                let (start, len) = self.pan.bar(b.w, self.pan_most(), track.w);
                let at = m.x - track.x - start;
                self.pan.held = true;
                Press::Pan(if (0.0..len).contains(&at) { at } else { len * 0.5 })
            }
            Spot::Twist(i) => return self.unfold(i, None),
            Spot::Drive(i) => {
                self.select_drive(Some(i), false);
                if m.clicks == 2 && !m.mods.ctrl && !m.mods.shift {
                    self.run(Command::Open);
                }
                return;
            }
            Spot::Blank(_) if self.on_computer() => return self.select_drive(None, false),
            Spot::File(column, i, name) => {
                let Some(e) = self.entry(column, i).cloned() else { return };
                let was_chosen = self.columns[self.scroll_index(column)].chosen.contains(&e.path);
                if m.clicks == 2 && !m.mods.ctrl && !m.mods.shift {
                    return self.open_chosen();
                }
                // Several that are chosen stay so, they may be carried away together.
                if !was_chosen || m.mods.shift || m.mods.ctrl {
                    self.choose(column, i, m.mods.shift, m.mods.ctrl);
                } else if self.at != column && self.shape() == View::Columns {
                    self.at = column;
                    self.settle();
                }
                Press::File { column, i, x: m.x, y: m.y, was_chosen, name, mods: m.mods }
            }
            Spot::Blank(column) => {
                if self.shape() == View::Columns {
                    // A click below the files of a column leaves nothing chosen in it.
                    if self.at != column || !self.columns[column].chosen.is_empty() {
                        self.at = column;
                        self.columns[column].clear();
                        self.settle();
                    }
                    Press::Spot(spot)
                } else {
                    let last = self.columns.len() - 1;
                    let before = if m.mods.ctrl || m.mods.shift { self.columns[last].chosen.clone() } else { HashSet::new() };
                    if before.is_empty() {
                        self.choose_none();
                    }
                    Press::Band(Band { from: self.inside(m.x, m.y), before })
                }
            }
            Spot::Field => {
                if self.rename.is_none() && self.address.is_none() {
                    self.search.focus = true;
                }
                self.point_field(m.x, m.mods.shift);
                if m.clicks == 2 {
                    self.typing().into_iter().for_each(|f| f.select_all());
                }
                Press::Letters
            }
            Spot::Handle => {
                if m.clicks == 2 { self.expand(m.mods); } else { self.acts.push(Act::Grab); }
                return;
            }
            Spot::Tool(tool) if self.opens_menu(tool) => return self.tool_menu(tool),
            Spot::Tab(i) => {
                self.select_tab(i);
                Press::Tab { grab: m.x - self.tab_rect(i).x, from: m.x, moves: false }
            }
            _ => Press::Spot(spot),
        };
        self.touched(spot);
        self.pointer.down = Some(down);
    }

    fn touched(&mut self, spot: Spot) {
        match spot {
            Spot::Setting(_) => self.dirty.all = true,
            Spot::Light(_) => self.dirty.lights = true,
            Spot::Tool(_) | Spot::Tab(_) | Spot::TabCross(_) | Spot::NewTab => self.dirty.tools = true,
            Spot::Place(_) => self.dirty.side = true,
            Spot::Drive(i) if self.on_computer() => self.dirty.include(self.cards().card(i).grow(2.0)),
            _ => {}
        }
    }

    /// A point of the window as a point of the folder on view.
    pub(super) fn inside(&self, x: f32, y: f32) -> (f32, f32) {
        let b = self.body();
        (x - b.x + self.band_offset(), y - b.y + self.current().scroll.at())
    }

    pub(super) fn band_offset(&self) -> f32 {
        if self.shape() == View::Gallery || self.free_grid.is_some() { self.pan.at() } else { 0.0 }
    }

    fn point_field(&mut self, x: f32, extend: bool) {
        let (field, place) = match (&mut self.rename, &mut self.address) {
            (Some(r), _) => (&mut r.field, &r.place),
            (_, Some(a)) => (&mut a.field, &a.place),
            _ => (&mut self.search.field, &self.search.place),
        };
        field.point(x - place.at.x, extend, |s| place.ends.get(s.chars().count().wrapping_sub(1)).copied().unwrap_or(f32::MAX));
        (self.dirty.main, self.dirty.tools) = (true, true);
    }

    pub fn pointer_moved(&mut self, x: f32, y: f32) {
        (self.pointer.x, self.pointer.y) = (x, y);
        let over = self.spot(x, y);
        if self.pointer.over != Some(over) {
            for s in [self.pointer.over, Some(over)].into_iter().flatten() {
                self.touched(s);
            }
            self.pointer.over = Some(over);
        }
        let b = self.body();
        match &self.pointer.down {
            Some(Press::Setting(i)) if self.options.is_some() => self.set_option(*i, Some(x), 0),
            Some(Press::Side(d)) => {
                self.prefs.side = (x - d).clamp(SIDE_LEAST, SIDE_MOST.min(self.prefs.size.0 * 0.5));
                self.dirty.all = true;
            }
            Some(Press::Column(i, d)) => {
                let (i, w) = (*i, (x - d).max(COLUMN_LEAST));
                if let Some(f) = self.columns.get_mut(i) {
                    f.width = w;
                    self.dirty.main = true;
                }
            }
            Some(Press::Head(i, d)) => {
                let i = *i;
                let others: f32 = (0..3).filter(|j| *j != i - 1).map(|j| self.widths[j]).sum();
                self.widths[i - 1] = (d - x).clamp(56.0, (b.w - others - 140.0).max(56.0));
                (self.dirty.main, self.dirty.tools) = (true, true);
            }
            Some(Press::Bar(i, d)) => {
                let (i, track) = (*i, self.track(*i));
                let most = self.scroll_most(i);
                let to = Scroll::from_bar(b.h, most, track.h, y - d - track.y);
                self.columns[i].scroll.jump(to, most);
                self.dirty.main = true;
            }
            Some(Press::Pan(d)) => {
                let (track, most) = (self.pan_track(), self.pan_most());
                let to = Scroll::from_bar(b.w, most, track.w, x - d - track.x);
                self.pan.jump(to, most);
                self.pan_changed();
            }
            Some(Press::File { x: x0, y: y0, .. }) if (x - x0).hypot(y - y0) > CARRY => {
                let files = self.chosen_paths();
                if !files.is_empty() {
                    self.pointer.down = Some(Press::Carried(self.inside(*x0, *y0)));
                    let files: Arc<[PathBuf]> = files.into();
                    self.acts.push(Act::Carry(files.clone()));
                    self.drag = Some(Drag { files, own: true, over: None, moves: None, since: 0.0, copy: false });
                    self.target(x, y);
                }
            }
            Some(Press::Tab { grab, from, moves }) => {
                let (grab, from) = (*grab, *from);
                if self.tab_count() > 1 && (*moves || (x - from).abs() > CARRY) {
                    self.pointer.down = Some(Press::Tab { grab, from, moves: true });
                    self.drag_tab(x, grab);
                }
            }
            Some(Press::Band(_)) => self.stretch_band(),
            Some(Press::Letters) => self.point_field(x, true),
            Some(Press::Carried(_)) => self.target(x, y),
            _ => {}
        }
    }

    pub(super) fn band(&self) -> Option<Rect> {
        let Some(Press::Band(b)) = &self.pointer.down else { return None };
        let (x, y) = self.inside(self.pointer.x, self.pointer.y);
        let r = Rect::new(b.from.0.min(x), b.from.1.min(y), (b.from.0 - x).abs(), (b.from.1 - y).abs());
        (r.w + r.h > 3.0).then_some(r)
    }

    fn stretch_band(&mut self) {
        self.dirty.main = true;
        let Some(band) = self.band() else { return };
        let column = self.columns.len() - 1;
        let (body, scroll) = (self.body(), self.columns[column].scroll.at());
        let band = band.shift(body.x - self.band_offset(), body.y - scroll);
        let meets = |r: Rect| r.x < band.right() && band.x < r.right() && r.y < band.bottom() && band.y < r.bottom();
        // Restrict selection to the rows intersecting the band even when the folder is very large.
        let first = self.cell(column, 0);
        let (start, end, manual): (_, _, &[usize]) = if let Some(grid) = &self.free_grid {
            let top = (band.y - body.y + scroll) / first.h;
            (0, 0, grid.between(top, top + band.h / first.h))
        } else if self.shape() == View::Gallery {
            (((band.x - first.x) / THUMB) as usize, ((band.right() - first.x) / THUMB).ceil() as usize, &[])
        } else {
            let per_row = if self.shape() == View::Icons { self.per_row() } else { 1 };
            (((band.y - first.y) / first.h) as usize * per_row, ((band.bottom() - first.y) / first.h).ceil() as usize * per_row, &[])
        };
        let icons = (self.shape() == View::Icons).then(|| self.metrics());
        let touched = (start..end.min(self.rows.len())).chain(manual.iter().copied()).filter(|i| {
            let r = self.cell(column, *i);
            if let Some(m) = icons { meets(m.icon(r).grow(4.0)) || meets(m.label(r)) } else { meets(r) }
        });
        let mut chosen: HashSet<PathBuf> = touched.map(|i| self.rows[i].entry.path.clone()).collect();
        if let Some(Press::Band(b)) = &self.pointer.down {
            chosen.extend(b.before.iter().cloned());
        }
        if chosen != self.columns[column].chosen {
            let f = &mut self.columns[column];
            (f.lead, f.anchor) = (chosen.iter().next().cloned(), chosen.iter().next().cloned());
            f.chosen = chosen;
            self.pick();
            self.update_preview();
        }
    }

    pub fn release(&mut self, m: Mouse) {
        let down = self.pointer.down.take();
        let over = self.spot(m.x, m.y);
        self.dirty.main = true;
        self.pan.held = false;
        self.columns.iter_mut().for_each(|f| f.scroll.held = false);
        match down {
            Some(Press::Spot(s)) => {
                self.touched(s);
                if s == over {
                    self.click(s, m.mods);
                }
            }
            Some(Press::File { column, i, was_chosen: true, name, mods, .. }) if !mods.ctrl && !mods.shift => {
                let one = self.columns[self.scroll_index(column)].chosen.len() == 1;
                if !one {
                    self.choose(column, i, false, false);
                } else if name && let Some(e) = self.entry(column, i) {
                    self.pointer.soon = Some((e.path.clone(), 0.0));
                }
            }
            Some(Press::Tab { .. }) => self.drop_tab(),
            Some(Press::Carried(grab)) => {
                if self.place_icons(grab, m, over) {
                    self.carried_away();
                    return;
                }
                self.target(m.x, m.y);
                self.put_down(m.mods);
            }
            _ => {}
        }
    }

    /// The wheel was pressed: a folder opens in a tab behind this one, and a tab closes.
    pub fn middle(&mut self, m: Mouse) {
        if self.options.is_some() {
            self.toggle_options();
            return;
        }
        match self.spot(m.x, m.y) {
            Spot::Tab(i) | Spot::TabCross(i) => self.close_tab(i),
            Spot::Drive(i) => {
                if let Some(path) = self.drives().get(i).filter(|d| d.space.accessible()).map(|d| d.path().to_owned()) {
                    self.new_tab(&path, true);
                }
            }
            Spot::File(column, i, _) => {
                if let Some(e) = self.entry(column, i).filter(|e| e.folder).cloned() {
                    self.new_tab(&e.path, true);
                }
            }
            Spot::Place(i) => {
                if let Some(p) = self.places.get(i).map(|p| p.path.clone()).filter(|p| p != Path::new(TRASH) && self.unavailable_drive(p).is_none()) {
                    self.new_tab(&p, true);
                }
            }
            _ => {}
        }
    }

    /// The title bar and green button both use the whole monitor. Alt explicitly selects the work area.
    fn expand(&mut self, mods: Mods) {
        self.acts.push(if mods.alt && !self.full { Act::Zoom } else { Act::Full });
    }

    fn click(&mut self, s: Spot, mods: Mods) {
        match s {
            Spot::Setting(i) if self.options.is_some() => self.set_option(i, None, 0),
            Spot::Light(0) => self.acts.push(Act::Close),
            Spot::Light(1) if self.full => {}
            Spot::Light(1) => self.acts.push(Act::Minimize),
            Spot::Light(_) => {
                // What was wanted there is done: the menu does not come after that.
                self.linger = tiler::LINGER;
                self.expand(mods);
            }
            Spot::Place(i) => {
                if let Some(p) = self.places.get(i).map(|p| p.path.clone()) {
                    self.open_place(&p);
                }
            }
            Spot::Head(by) => self.sort_by(by),
            Spot::Path => self.start_address(),
            Spot::TabCross(i) => self.close_tab(i),
            Spot::NewTab => self.run(Command::Tab(TabDo::New)),
            Spot::Crumb(i) => {
                if let Some(p) = self.brush.crumbs.get(i).map(|c| c.0.clone()).filter(|p| p != self.folder()) {
                    self.go(&p);
                }
            }
            Spot::Tool(tool) => match tool {
                Tool::Back => self.back(),
                Tool::Forward => self.forward(),
                Tool::Refresh => self.run(Command::RefreshDrives),
                Tool::Show(v) => self.set_view(v),
                Tool::NewFolder => self.run(Command::NewFolder),
                Tool::Look => self.run(Command::Look),
                Tool::Search => self.start_search(),
                Tool::Clear => self.end_search(),
                _ => {}
            },
            _ => {}
        }
    }

    /// The right button: a menu for what is under the pointer.
    pub fn context(&mut self, m: Mouse) {
        if self.options.is_some() {
            self.toggle_options();
            return;
        }
        self.pointer.soon = None;
        self.commit_rename();
        self.end_address();
        let items = match self.spot(m.x, m.y) {
            Spot::Drive(i) => {
                self.select_drive(Some(i), false);
                menus::of_drives(&self.facts())
            }
            Spot::Blank(_) if self.on_computer() => {
                self.select_drive(None, false);
                menus::of_drives(&self.facts())
            }
            Spot::File(column, i, _) => {
                let path = self.entry(column, i).map(|e| e.path.clone());
                if path.is_some_and(|p| !self.columns[self.scroll_index(column)].chosen.contains(&p)) {
                    self.choose(column, i, false, false);
                }
                self.at = self.at.max(if self.shape() == View::Columns { column } else { 0 });
                if self.ask_programs() {
                    // It opens as soon as they are known.
                    self.late = Some((m.x, m.y, 0.0));
                    return;
                }
                menus::of_file(&self.facts())
            }
            Spot::Blank(column) => {
                let i = self.scroll_index(column);
                self.at = i;
                self.columns[i].clear();
                self.settle();
                menus::of_folder(&self.facts())
            }
            Spot::Head(_) => menus::of_headings(&self.facts()),
            Spot::Tab(i) | Spot::TabCross(i) => menus::of_tab(&self.facts(), i),
            Spot::Place(i) if self.places[i].path != Path::new(TRASH) => {
                let path = &self.places[i].path;
                if self.unavailable_drive(path).is_some() {
                    vec![crate::ui::menu::Item::new(computer_name(), Command::Go(path.clone())).sign(Sign::Computer)]
                } else {
                    menus::of_place(path, self.favorite_state(path) == Some(true))
                }
            }
            _ => return,
        };
        self.acts.push(Act::Menu(items, m.x, m.y));
    }

    /// Notches of the wheel, positive to the right and downwards.
    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        if self.options.is_some() {
            if let Some(i) = self.option_at(x, y).filter(|i| dy != 0.0 && self.controls()[*i].scale().is_some()) {
                self.set_option(i, None, -dy.signum() as i8);
            }
            return;
        }
        let b = self.body();
        if x < self.left() {
            let most = self.side_most();
            return self.side_scroll.wheel(dy, most);
        }
        if !b.contains(x, y) {
            return;
        }
        if self.shape() == View::Gallery {
            let most = self.pan_most();
            return self.pan.wheel(if dx.abs() > dy.abs() { dx } else { dy }, most);
        }
        let column = match self.shape() {
            View::Columns => self.column_rects().iter().position(|r| r.contains(x, y)),
            _ => Some(self.columns.len() - 1),
        };
        if let Some(i) = column.filter(|_| dy != 0.0) {
            let most = self.scroll_most(i);
            self.columns[i].scroll.wheel(dy, most);
        }
        if dx != 0.0 {
            let most = self.pan_most();
            self.pan.wheel(dx, most);
        }
    }

    /// The mouse was taken away in the middle of something: that has ended without anything coming of it.
    pub fn lost(&mut self) {
        if self.pointer.down.is_some() {
            self.pan.held = false;
            self.columns.iter_mut().for_each(|f| f.scroll.held = false);
            self.drop_tab();
            self.pointer.down = None;
            self.carried_away();
            self.dirty.tools = true;
        }
    }

    /// Whether letters go into a field now.
    pub fn is_typing(&self) -> bool {
        self.rename.is_some() || self.address.is_some() || self.search.open && self.search.focus
    }

    /// The pointer is not over the window any more.
    pub fn left_window(&mut self) {
        if self.pointer.down.is_none()
            && let Some(s) = self.pointer.over.take()
        {
            self.touched(s);
        }
    }

    pub(super) fn step_hold(&mut self, dt: f32) {
        if let Some((path, t)) = &mut self.pointer.soon {
            *t += dt;
            if *t > HESITATE {
                let path = path.clone();
                self.pointer.soon = None;
                self.start_rename(path);
            }
        }
        // Near the upper and lower end the folder comes along.
        if self.drag.is_none() && !matches!(self.pointer.down, Some(Press::Band(_))) {
            return;
        }
        let (b, x, y) = (self.body(), self.pointer.x, self.pointer.y);
        if self.shape() == View::Gallery || self.free_grid.is_some() {
            let way = if x < b.x + 18.0 && x > b.x - 40.0 { -1.0 } else if x > b.right() - 18.0 && x < b.right() + 40.0 { 1.0 } else { 0.0 };
            if way != 0.0 {
                let (most, from) = (self.pan_most(), self.pan.goal());
                self.pan.jump(from + way * DRIFT * dt, most);
                self.dirty.main |= self.pan.goal() != from;
                if matches!(self.pointer.down, Some(Press::Band(_))) {
                    self.stretch_band();
                } else {
                    self.target(x, y);
                }
            }
            if self.shape() == View::Gallery { return; }
        }
        let way = if y < b.y + 18.0 && y > b.y - 40.0 { -1.0 } else if y > b.bottom() - 18.0 && y < b.bottom() + 60.0 { 1.0 } else { 0.0 };
        let column = match self.shape() {
            View::Columns => self.column_rects().iter().position(|r| x >= r.x && x < r.right()),
            _ => Some(self.columns.len() - 1),
        };
        if let Some(i) = column.filter(|_| way != 0.0) {
            let (most, from) = (self.scroll_most(i), self.columns[i].scroll.goal());
            self.columns[i].scroll.jump(from + way * DRIFT * dt, most);
            if matches!(self.pointer.down, Some(Press::Band(_))) {
                self.stretch_band();
            } else {
                self.target(x, y);
            }
        }
    }

    // ---- carrying

    /// Files from another program or window are over this one.
    pub fn carried_over(&mut self, files: &[PathBuf], x: f32, y: f32, copy: bool) {
        let files = self.drag.as_ref().filter(|d| d.files.as_ref() == files).map(|d| d.files.clone()).unwrap_or_else(|| files.into());
        self.carried_group(files, x, y, copy);
    }

    /// OLE sends the same delivery on each movement, even for thousands of files.
    pub fn carried_group(&mut self, files: Arc<[PathBuf]>, x: f32, y: f32, copy: bool) {
        (self.pointer.x, self.pointer.y) = (x, y);
        if self.drag.as_ref().is_none_or(|d| !Arc::ptr_eq(&files, &d.files) || copy != d.copy) {
            if self.takes().is_some() {
                (self.dirty.main, self.dirty.side) = (true, true);
            }
            self.drag = Some(Drag { files, own: false, over: None, moves: None, since: 0.0, copy });
        }
        self.target(x, y);
    }

    /// The folder that would take what is carried now.
    pub fn takes(&self) -> Option<&Path> {
        self.drag.as_ref().filter(|d| d.moves.is_some())?.over.as_deref()
    }

    pub fn moves_here(&self) -> Option<bool> {
        self.drag.as_ref()?.moves
    }

    /// They have left again, or the user has thought better of it.
    pub fn carried_away(&mut self) {
        self.drag = None;
        if matches!(self.pointer.down, Some(Press::Carried(_))) {
            self.pointer.down = None;
        }
        (self.dirty.main, self.dirty.side) = (true, true);
    }

    /// What is carried from this window, and where the pointer has it.
    pub fn carrying(&self) -> Option<usize> {
        self.drag.as_ref().filter(|d| d.own).map(|d| d.files.len())
    }

    /// Everything that is carried over this window, from wherever it comes.
    pub fn carried_files(&self) -> &[PathBuf] {
        self.drag.as_ref().map_or(&[], |d| &d.files)
    }

    /// The shell takes over this group when the pointer leaves the source window.
    pub fn outgoing_files(&self) -> Option<Arc<[PathBuf]>> {
        self.drag.as_ref().filter(|d| d.own).map(|d| d.files.clone())
    }

    /// Puts down what is carried. On another disk it is copied, as on the Mac and in Windows.
    pub fn put_down(&mut self, mods: Mods) {
        let Some(d) = self.drag.take() else { return };
        self.carried_away();
        let (Some(into), Some(same_disk)) = (d.over, d.moves) else { return };
        let files = d.files.to_vec();
        let job = if into == Path::new(TRASH) {
            Job::Trash(files)
        } else if !mods.ctrl && !d.copy && (mods.shift || same_disk) {
            Job::Move { files, into }
        } else {
            Job::Copy { files, into }
        };
        self.acts.push(Act::Do(job));
    }

    pub(super) fn drop_target(&self, spot: Spot, x: f32) -> Option<&Path> {
        if self.searching() && x >= self.left() {
            return None;
        }
        match spot {
            Spot::Place(i) => self.places.get(i).map(|p| p.path.as_path()),
            Spot::Drive(i) => self.drives().get(i).filter(|d| d.space.accessible()).map(Drive::path),
            Spot::File(column, i, _) => match self.entry(column, i) {
                Some(e) if e.folder => Some(e.path.as_path()),
                _ => Some(self.columns[self.scroll_index(column)].path.as_path()),
            },
            Spot::Blank(column) => Some(self.columns[self.scroll_index(column)].path.as_path()),
            Spot::Crumb(i) => self.brush.crumbs.get(i).map(|c| c.0.as_path()),
            Spot::Tab(i) | Spot::TabCross(i) => Some(self.tab_folder(i)),
            _ => None,
        }.filter(|path| path.as_os_str() != COMPUTER && self.unavailable_drive(path).is_none())
    }

    // ---- the keyboard

    /// Opens or closes a folder in the list.
    fn unfold(&mut self, i: usize, to: Option<bool>) {
        let Some(e) = self.rows.get(i).map(|r| r.entry.clone()).filter(|e| e.folder) else { return };
        let open = to.unwrap_or(!self.unfolded.contains(&e.path));
        if open {
            self.unfolded.insert(e.path.clone());
        } else {
            // What was open inside is closed as well, or it would be read for nobody.
            self.unfolded.retain(|p| !p.starts_with(&e.path));
        }
        self.sync();
    }

    /// Returns whether the key meant something here.
    pub fn key(&mut self, key: Key, mods: Mods) -> bool {
        if self.option_key(key, mods) {
            return true;
        }
        self.pointer.soon = None;
        if key == Key::Escape && self.drag.is_some() {
            self.carried_away();
            return true;
        }
        if key == Key::Char('c') && mods.ctrl && mods.alt && !mods.shift && self.rename.is_none() {
            self.end_address();
            self.run(Command::Go(COMPUTER.into()));
            return true;
        }
        if self.typing().is_some() && self.key_in_field(key, mods) {
            return true;
        }
        if mods.ctrl {
            return self.shortcut(key, mods);
        }
        if self.on_computer() && self.drive_key(key, mods) {
            return true;
        }
        if key == Key::F5 && self.on_computer() {
            self.run(Command::RefreshDrives);
            return true;
        }
        if key == Key::F11 {
            self.run(Command::FullScreen);
            return true;
        }
        let (n, column) = (self.count(), self.focus_index());
        let lead = self.columns[column].lead.clone().and_then(|l| self.index_of(column, &l));
        let page = match self.shape() {
            View::Gallery => self.body().w / THUMB,
            View::Icons => self.body().h / self.metrics().height * self.per_row() as f32,
            _ => self.body().h / ROW,
        } as usize;
        let step = if self.shape() == View::Icons { self.per_row() } else { 1 };
        let to = |f: usize| Some(f.min(n.saturating_sub(1)));
        let next = match (key, lead) {
            (Key::Enter, _) if mods.alt => {
                self.run(Command::Info);
                return true;
            }
            // Nobody presses it for anything else in a list of files, and the Explorer goes back.
            (Key::Backspace, _) => {
                self.back();
                return true;
            }
            (Key::Left | Key::Right, _) if mods.alt => {
                if key == Key::Left { self.back() } else { self.forward() }
                return true;
            }
            (Key::Up, _) if mods.alt => {
                self.up();
                return true;
            }
            (Key::Up | Key::Down | Key::Left | Key::Right, Some(i)) if self.free_grid.is_some() => {
                self.free_grid.as_ref().map(|grid| grid.neighbor(i, key))
            }
            (Key::Home, _) => to(0),
            (Key::End, _) => to(usize::MAX),
            (Key::Up, None) => to(usize::MAX),
            (Key::Down, None) => to(0),
            (Key::Up, Some(i)) => (i >= step).then(|| i - step).or(Some(i)),
            (Key::Down, Some(i)) => if i + step < n { Some(i + step) } else if self.shape() == View::Icons && i / step < (n - 1) / step { Some(n - 1) } else { Some(i) },
            (Key::PageUp, i) => to(i.unwrap_or(0).saturating_sub(page.max(1))),
            (Key::PageDown, i) => to(i.unwrap_or(0) + page.max(1)),
            (Key::Left | Key::Right, _) => return self.sideways(key == Key::Right, lead, mods),
            (Key::Enter | Key::F2, Some(_)) => {
                self.run(Command::Rename);
                return true;
            }
            (Key::Delete, _) => {
                self.run(Command::Trash);
                return true;
            }
            (Key::Escape, _) => {
                if self.looking {
                    self.run(Command::Look)
                } else if self.search.open {
                    self.end_search()
                } else if self.full {
                    self.run(Command::FullScreen)
                } else {
                    self.choose_none()
                }
                return true;
            }
            (Key::Tab, _) if n > 0 => to(lead.map_or(0, |i| (i + 1) % n)),
            _ => return false,
        };
        if let Some(i) = next.filter(|_| n > 0) {
            self.choose(column, i, mods.shift && key != Key::Tab, false);
        }
        true
    }

    fn sideways(&mut self, right: bool, lead: Option<usize>, mods: Mods) -> bool {
        match self.shape() {
            View::Icons | View::Gallery => {
                let n = self.rows.len();
                let to = match lead {
                    None => 0,
                    Some(i) if right => (i + 1).min(n.saturating_sub(1)),
                    Some(i) => i.saturating_sub(1),
                };
                self.choose(0, to, mods.shift, false);
            }
            View::List => {
                let Some(i) = lead else { return false };
                let e = self.rows[i].entry.clone();
                if right {
                    self.unfold(i, Some(true));
                } else if self.unfolded.contains(&e.path) {
                    self.unfold(i, Some(false));
                } else if let Some(p) = (0..i).rev().find(|j| self.rows[*j].depth < self.rows[i].depth) {
                    self.choose(0, p, false, false);
                }
            }
            View::Columns if right => {
                // Up deliberately left the child selected without opening it.
                if self.at + 1 == self.columns.len() && let [e] = self.chosen() && e.folder {
                    self.enter(&e.path.clone());
                    return true;
                }
                // Into the folder that is open to the right, once it has been read.
                if self.at + 1 < self.columns.len() {
                    self.at += 1;
                    if self.count() > 0 {
                        self.choose(self.at, 0, false, false);
                    } else {
                        self.at -= 1;
                    }
                }
            }
            View::Columns => {
                if self.at > 0 {
                    self.columns[self.at].clear();
                    self.at -= 1;
                    self.settle();
                }
            }
        }
        true
    }

    fn key_in_field(&mut self, key: Key, mods: Mods) -> bool {
        if self.rename.is_none() && self.address.is_some() {
            match key {
                Key::Enter => {
                    self.follow_address();
                    return true;
                }
                Key::Escape => {
                    self.end_address();
                    return true;
                }
                Key::Up | Key::Down | Key::Tab => return true,
                _ => {}
            }
        }
        let renaming = self.rename.is_some();
        let Some(f) = self.typing() else { return false };
        let word = mods.ctrl;
        match key {
            Key::Left => f.go(if word { Step::WordLeft } else { Step::Left }, mods.shift),
            Key::Right => f.go(if word { Step::WordRight } else { Step::Right }, mods.shift),
            Key::Home => f.go(Step::Start, mods.shift),
            Key::End => f.go(Step::End, mods.shift),
            Key::Backspace | Key::Delete => {
                if word && !f.has_selection() {
                    f.go(if key == Key::Delete { Step::WordRight } else { Step::WordLeft }, true);
                }
                f.erase(key == Key::Delete);
                self.typed_into();
            }
            Key::Char('a') if mods.ctrl => f.select_all(),
            Key::Char('c' | 'x') if mods.ctrl => {
                let chosen = f.parts().1;
                if key == Key::Char('x') && !chosen.is_empty() {
                    f.erase(true);
                    self.typed_into();
                }
                if !chosen.is_empty() {
                    self.acts.push(Act::CopyText(chosen));
                }
            }
            Key::Char('v') if mods.ctrl => self.acts.push(Act::PasteText),
            Key::Enter | Key::Tab if renaming => self.commit_rename(),
            Key::Escape if renaming => self.rename = None,
            Key::Up | Key::Down if renaming => {}
            Key::Escape => self.end_search(),
            Key::Down | Key::Enter => {
                self.search.focus = false;
                if self.focus().lead.is_none() && self.count() > 0 {
                    self.choose(self.focus_index(), 0, false, false);
                }
            }
            _ => return mods.ctrl && renaming,
        }
        (self.dirty.main, self.dirty.tools) = (true, true);
        true
    }

    fn shortcut(&mut self, key: Key, mods: Mods) -> bool {
        let c = match (key, mods.shift, mods.alt) {
            (Key::Char('n'), false, _) => Command::NewWindow,
            (Key::Char('n'), true, _) => Command::NewFolder,
            (Key::Char('o') | Key::Down, ..) => Command::Open,
            (Key::Up, ..) => Command::Up,
            (Key::Char('t'), false, true) => Command::Toolbar,
            (Key::Char('t'), true, false) => Command::TabBar,
            (Key::Char('s'), false, true) => Command::Side,
            (Key::Char('t'), ..) => Command::Tab(TabDo::New),
            (Key::Tab | Key::PageDown, false, _) => Command::Tab(TabDo::Next),
            (Key::Tab, true, _) | (Key::PageUp, ..) => Command::Tab(TabDo::Previous),
            (Key::Char('w'), false, _) => Command::Tab(TabDo::Close(self.tabs.at)),
            (Key::Char('w'), true, _) => Command::Close,
            (Key::Char('m'), ..) => Command::Minimize,
            (Key::Char('i'), ..) => Command::Info,
            (Key::Char('j'), ..) => Command::ViewOptions,
            (Key::Char('d'), ..) => Command::Twin,
            (Key::Char('y'), ..) => Command::Look,
            (Key::Char('f'), _, true) => Command::FullScreen,
            (Key::Char('f'), ..) => Command::Find,
            (Key::Char('z'), false, _) => Command::Undo,
            (Key::Char('z'), true, _) => Command::Redo,
            (Key::Char('x'), ..) => Command::Cut,
            (Key::Char('r'), false, false) if self.on_computer() => Command::RefreshDrives,
            (Key::Char('c'), true, _) => Command::CopyPath,
            (Key::Char('c'), false, _) => Command::Copy,
            (Key::Char('v'), _, alt) => if alt { Command::MoveHere } else { Command::Paste },
            (Key::Char('a'), true, _) => Command::Deselect,
            (Key::Char('a'), false, _) => Command::All,
            (Key::Char('1'), ..) => Command::Show(View::Icons),
            (Key::Char('2'), ..) => Command::Show(View::List),
            (Key::Char('3'), ..) => Command::Show(View::Columns),
            (Key::Char('4'), ..) => Command::Show(View::Gallery),
            (Key::Char('['), ..) => Command::Back,
            (Key::Char(']'), ..) => Command::Forward,
            (Key::Char('.'), true, _) => Command::Hidden,
            (Key::Char('g'), true, _) | (Key::Char('l'), ..) => Command::GoTo,
            (Key::Backspace | Key::Delete, ..) => Command::Trash,
            _ => return false,
        };
        self.run(c);
        true
    }

    /// A letter was typed: it goes into the open field, or finds the next name that begins like this.
    pub fn letter(&mut self, c: char) {
        if self.options.is_some() {
            if c == ' ' {
                self.option_key(Key::Char(' '), Mods::default());
            }
            return;
        }
        if c.is_control() {
            return;
        }
        if let Some(f) = self.typing() {
            f.insert(c.encode_utf8(&mut [0; 4]));
            self.typed_into();
            return;
        }
        if self.on_computer() {
            if let Some(i) = self.drives().iter().position(|d| d.letter().eq_ignore_ascii_case(&c)) {
                self.select_drive(Some(i), true);
            }
            return;
        }
        if c == ' ' && self.typed.1 > 1.0 {
            self.run(Command::Look);
            return;
        }
        if self.typed.1 > 1.0 {
            self.typed.0.clear();
        }
        self.typed.0.extend(c.to_lowercase());
        self.typed.1 = 0.0;
        let (column, start) = (self.focus_index(), self.typed.0.clone());
        let hit = (0..self.count()).find(|i| self.entry(column, *i).is_some_and(|e| e.label.to_lowercase().starts_with(&start)));
        if let Some(i) = hit {
            self.choose(column, i, false, false);
        }
    }
}
