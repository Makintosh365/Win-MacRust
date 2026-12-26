//! Manual icon positions (scenes 149–158). Coordinates are in cells, so changing
//! the icon size or the display scale keeps the relative arrangement intact.

use super::*;
use super::input::Spot;
use std::ffi::OsString;

#[derive(Clone, Debug, PartialEq)]
struct Pin {
    name: OsString,
    created: u64,
    x: f32,
    y: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct Layout {
    columns: usize,
    /// Only the items the user actually moved, in stacking order.
    pins: Vec<Pin>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layouts(HashMap<PathBuf, Arc<Layout>>);

impl Layouts {
    pub fn parse(text: &str) -> Self {
        let mut layouts = Self::default();
        let mut current = None;
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some(header) = line.strip_prefix("folder\t") {
                current = None;
                let Some((columns, folder)) = header.split_once('\t') else { continue };
                let Ok(columns @ 1..=4096) = columns.parse::<usize>() else { continue };
                if !Path::new(folder).is_absolute() || folder.chars().any(char::is_control) { continue; }
                let layout = Layout { columns, pins: Vec::new() };
                current = Some(Arc::make_mut(layouts.0.entry(folder.into()).or_insert_with(|| Arc::new(layout))));
            } else if let Some(layout) = current.as_mut() {
                let mut fields = line.splitn(4, '\t');
                let (Some(x), Some(y), Some(t), Some(name)) = (fields.next(), fields.next(), fields.next(), fields.next()) else { continue };
                let (Ok(x), Ok(y), Ok(created)) = (x.parse::<f32>(), y.parse::<f32>(), t.parse::<u64>()) else { continue };
                if (0.0..=4096.0).contains(&x) && (0.0..=1_000_000.0).contains(&y)
                    && Path::new(name).file_name().is_some_and(|s| s == name) && !name.chars().any(char::is_control)
                {
                    layout.pins.push(Pin { name: name.into(), created, x, y });
                }
            }
        }
        layouts
    }

    pub fn text(&self) -> String {
        use std::fmt::Write;
        let mut rows: Vec<_> = self.0.iter().collect();
        rows.sort_unstable_by(|a, b| a.0.as_os_str().cmp(b.0.as_os_str()));
        let mut text = String::new();
        for (folder, layout) in rows {
            let Some(name) = folder.to_str().filter(|n| !n.chars().any(char::is_control)) else { continue };
            let _ = writeln!(text, "folder\t{}\t{}", layout.columns, name);
            for p in &layout.pins {
                let Some(file) = p.name.to_str().filter(|n| !n.chars().any(char::is_control)) else { continue };
                let _ = writeln!(text, "{}\t{}\t{}\t{}", p.x, p.y, p.created, file);
            }
        }
        text
    }

    /// Preserve changes in other folders and independent drags in the same
    /// folder. Resetting a folder to the automatic grid is an explicit action.
    pub fn merge_edits(&mut self, old: &Self, new: &Self) {
        self.0.retain(|folder, _| !old.0.contains_key(folder) || new.0.contains_key(folder));
        for (folder, now) in &new.0 {
            let was = old.0.get(folder);
            if was == Some(now) { continue; }
            let Some(live) = self.0.get_mut(folder) else {
                self.0.insert(folder.clone(), now.clone());
                continue;
            };
            if Some(&*live) == was {
                *live = now.clone();
                continue;
            }
            let earlier: HashMap<_, _> = was.into_iter().flat_map(|l| &l.pins).map(|p| (&p.name, p)).collect();
            let latest: HashMap<_, _> = now.pins.iter().map(|p| (&p.name, p)).collect();
            let live = Arc::make_mut(live);
            live.pins.retain(|pin| earlier.get(&pin.name) == latest.get(&pin.name));
            live.pins.extend(now.pins.iter().filter(|pin| earlier.get(&pin.name).copied() != Some(*pin)).cloned());
            if was.is_some_and(|l| l.columns != now.columns) { live.columns = now.columns; }
        }
    }

    /// The saved layout follows a directory when it is moved. Inside the same
    /// directory a rename keeps the icon's position. A move out frees that spot.
    pub fn follow(this: &mut Arc<Self>, paths: &[(PathBuf, PathBuf)]) -> bool {
        if this.0.is_empty() || paths.is_empty() { return false; }
        let index = tags::moves(paths);
        let changed: HashSet<_> = paths.iter().filter_map(|(from, _)| from.parent()).collect();
        let mut edits = Vec::new();
        for (folder, layout) in &this.0 {
            let to = tags::moved(&index, folder);
            let mut next = layout.clone();
            if changed.contains(folder.as_path()) {
                for (i, p) in layout.pins.iter().enumerate() {
                    if let Some(dest) = index.get(folder.join(&p.name).as_path()) {
                        let name = dest.file_name().filter(|_| dest.parent() == Some(to.as_ref().unwrap_or(folder)));
                        Arc::make_mut(&mut next).pins[i].name = name.unwrap_or_default().into();
                    }
                }
            }
            if !Arc::ptr_eq(layout, &next) {
                Arc::make_mut(&mut next).pins.retain(|p| !p.name.is_empty());
            } else if to.is_none() {
                continue;
            }
            edits.push((folder.clone(), to.unwrap_or_else(|| folder.clone()), next));
        }
        if edits.is_empty() { return false; }
        let all = &mut Arc::make_mut(this).0;
        for (old, _, _) in &edits { all.remove(old); }
        all.extend(edits.into_iter().map(|(_, new, layout)| (new, layout)));
        true
    }
}

struct Cell {
    x: f32,
    y: f32,
    z: usize,
}

/// Built on a directory change, never while scrolling. The ordinary grid has no
/// index at all. In manual mode a viewport query only visits intersecting rows.
pub(super) struct Free {
    pub columns: usize,
    pub width: f32,
    pub height: f32,
    cells: Vec<Cell>,
    by_y: Vec<usize>,
}

impl Free {
    fn new(rows: &[Row], layout: &Layout) -> Free {
        let columns = layout.columns;
        let pins: HashMap<_, _> = layout.pins.iter().enumerate().map(|(z, pin)| (pin.name.as_os_str(), (z, pin))).collect();
        let (mut width, mut height) = (0.0f32, 0.0f32);
        let cells: Vec<_> = rows.iter().enumerate().map(|(i, row)| {
            let e = &row.entry;
            let pin = e.path.file_name().and_then(|n| pins.get(n)).filter(|(_, p)| p.created == e.created);
            let c = if let Some((z, p)) = pin {
                Cell { x: p.x, y: p.y, z: rows.len() + z }
            } else {
                Cell { x: (i % columns) as f32, y: (i / columns) as f32, z: i }
            };
            width = width.max(c.x + 1.0);
            height = height.max(c.y + 1.0);
            c
        }).collect();
        let mut by_y: Vec<_> = (0..rows.len()).collect();
        by_y.sort_unstable_by(|&a, &b| cells[a].y.total_cmp(&cells[b].y));
        Free { columns, width, height, cells, by_y }
    }

    pub fn at(&self, i: usize) -> Option<(f32, f32)> {
        self.cells.get(i).map(|p| (p.x, p.y))
    }

    pub fn between(&self, top: f32, bottom: f32) -> &[usize] {
        let a = self.by_y.partition_point(|&i| self.cells[i].y + 1.0 < top);
        let b = self.by_y.partition_point(|&i| self.cells[i].y <= bottom);
        &self.by_y[a..b.max(a)]
    }

    pub fn depth(&self, i: usize) -> usize {
        self.cells[i].z
    }

    pub fn neighbor(&self, i: usize, key: Key) -> usize {
        let (x, y) = self.at(i).unwrap_or_default();
        let mut best = (f32::INFINITY, i);
        for (j, c) in self.cells.iter().enumerate() {
            let (dx, dy) = (c.x - x, c.y - y);
            let (ahead, across) = match key {
                Key::Up => (-dy, dx), Key::Down => (dy, dx), Key::Left => (-dx, dy), _ => (dx, dy),
            };
            let distance = ahead * ahead + 4.0 * across * across;
            if ahead > 0.01 && distance < best.0 {
                best = (distance, j);
            }
        }
        best.1
    }
}

impl Finder {
    pub fn set_layouts(&mut self, layouts: Arc<Layouts>) {
        if Arc::ptr_eq(&self.layouts, &layouts) { return; }
        let changed = match (self.layouts.0.get(self.folder()), layouts.0.get(self.folder())) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        self.layouts = layouts;
        if changed && self.can_arrange() {
            self.rebuild_grid();
            if self.free_grid.is_none() {
                self.pan = Scroll::default();
                let i = self.focus_index();
                self.columns[i].reveal = self.columns[i].lead.is_some();
                self.reveal();
            }
            self.dirty.main = true;
            self.menu_revision = self.menu_revision.wrapping_add(1);
        }
    }

    pub(super) fn can_arrange(&self) -> bool {
        self.shape() == View::Icons && !self.searching() && !self.on_computer()
    }

    pub(super) fn rebuild_grid(&mut self) {
        self.free_grid = if self.can_arrange() {
            self.layouts.0.get(self.folder()).map(|layout| Free::new(&self.rows, layout))
        } else { None };
    }

    fn arrange(&mut self, layout: Option<Layout>) {
        let mut all = self.layouts.clone();
        let layouts = &mut Arc::make_mut(&mut all).0;
        if let Some(layout) = layout {
            layouts.insert(self.folder().to_owned(), Arc::new(layout));
        } else {
            layouts.remove(self.folder());
        }
        self.set_layouts(all.clone());
        self.acts.push(Act::Arrange(all));
    }

    pub(super) fn manual(&mut self, on: bool) {
        if self.can_arrange() && on != self.free_grid.is_some() {
            self.arrange(on.then(|| Layout { columns: self.per_row(), pins: Vec::new() }));
        }
    }

    /// Only a drag that both starts and ends here can rearrange icons. Dropping
    /// on another folder still goes through the normal Windows move/copy path.
    pub(super) fn place_icons(&mut self, grab: (f32, f32), m: Mouse, over: Spot) -> bool {
        if !self.can_arrange() || m.mods.ctrl || m.mods.alt || m.mods.shift { return false; }
        let Some(d) = self.drag.as_ref().filter(|d| d.own && !d.files.is_empty()) else { return false };
        if !matches!(over, Spot::Blank(_)) && !matches!(over, Spot::File(_, i, _) if self.rows.get(i)
            .is_some_and(|r| !r.entry.folder || self.current().chosen.contains(&r.entry.path))) { return false; }
        if d.files.iter().any(|p| p.parent() != Some(self.folder())) { return false; }
        let files: HashSet<_> = d.files.iter().map(|p| p.as_path()).collect();
        let (b, g) = (self.body(), self.metrics());
        let (x, y) = self.inside(m.x, m.y);
        let (mut dx, mut dy) = ((x - grab.0) / g.width, (y - grab.1) / g.height);
        let mut pins = Vec::new();
        for (i, row) in self.rows.iter().enumerate().filter(|(_, r)| files.contains(r.entry.path.as_path())) {
            let Some(name) = row.entry.path.file_name() else { continue };
            let rect = self.cell(self.focus_index(), i);
            let x = (rect.x - b.x + self.band_offset() - ROW_SIDE) / g.width;
            let y = (rect.y - b.y + self.current().scroll.at()) / g.height;
            dx = dx.max(-x);
            dy = dy.max(-y);
            pins.push(Pin { name: name.into(), created: row.entry.created, x, y });
        }
        if pins.len() != files.len() { return false; }
        let mut layout = self.layouts.0.get(self.folder()).map(|l| (**l).clone())
            .unwrap_or_else(|| Layout { columns: self.per_row(), pins: Vec::new() });
        let changed: HashSet<_> = pins.iter().map(|p| &p.name).collect();
        layout.pins.retain(|p| !changed.contains(&p.name));
        for p in &mut pins {
            p.x = (p.x + dx).clamp(0.0, 4096.0);
            p.y = (p.y + dy).clamp(0.0, 1_000_000.0);
        }
        layout.pins.extend(pins);
        self.arrange(Some(layout));
        true
    }
}
