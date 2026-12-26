//! Finder's View Options and the shared geometry used for painting, selection and Quick Look.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub size: u8,
    pub spacing: u8,
    pub text: u8,
    pub right: bool,
    pub background: u8,
}

impl Default for Grid {
    fn default() -> Self {
        Self { size: 64, spacing: 16, text: 12, right: false, background: 0 }
    }
}

impl Grid {
    pub(super) fn parse(line: &str) -> Self {
        let mut g = Grid::default();
        for (field, n) in [Control::Size, Control::Spacing, Control::Text, Control::Right, Control::Background].into_iter().zip(line.split(',')) {
            if let Ok(value) = n.parse::<u8>() {
                match field {
                    Control::Size => g.size = value.clamp(32, 128),
                    Control::Spacing => g.spacing = value.min(40),
                    Control::Text => g.text = value.clamp(10, 16),
                    Control::Right => g.right = value == 1,
                    _ => g.background = if value < BACKGROUNDS { value } else { 0 },
                }
            }
        }
        g
    }

    /// The original measurements (scene 102) describe a 112 point grid with a 64 point icon.
    /// On a very narrow window keep even a large icon and its caption inside the body.
    pub(super) fn metrics(self, room: f32) -> Metrics {
        let space = self.spacing.min(40) as f32;
        let size = (self.size.clamp(32, 128) as f32).min((room - 16.0).max(16.0));
        let text = self.text.clamp(10, 16) as f32;
        let right = self.right && room >= size + 72.0;
        let width = if right { size + 124.0 + space } else { (size + 32.0 + space).max(86.0) };
        let height = if right { size + 14.0 + space * 0.5 } else { size + 48.0 + (text - 12.0) * 2.0 + (space - 16.0) * 0.25 };
        Metrics { width: width.min(room.max(1.0)), height, size, text, right }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub width: f32,
    pub height: f32,
    pub size: f32,
    pub text: f32,
    pub right: bool,
}

impl Metrics {
    pub fn icon(&self, cell: Rect) -> Rect {
        let s = self.size;
        if self.right {
            Rect::new(cell.x + 5.0, cell.cy() - s * 0.5, s, s)
        } else {
            Rect::new(cell.cx() - s * 0.5, cell.y + 13.5, s, s)
        }
    }

    pub fn label(&self, cell: Rect) -> Rect {
        if self.right {
            Rect::new(cell.x + self.size + 16.0, cell.cy() - self.text, cell.w - self.size - 22.0, self.text * 2.0)
        } else {
            Rect::new(cell.x + 5.0, cell.y + self.size + 18.0, cell.w - 10.0, 2.0 * self.text + 8.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Sort,
    Size,
    Spacing,
    Text,
    Right,
    First,
    Background,
    Reset,
    Hidden,
    Preview,
    Path,
    Status,
}

impl Control {
    pub fn title(self) -> &'static str {
        match self {
            Self::Sort => t("Сортировка", "Sort by"),
            Self::Size => t("Размер значков", "Icon size"),
            Self::Spacing => t("Шаг сетки", "Grid spacing"),
            Self::Text => t("Размер текста", "Text size"),
            Self::Right => t("Подписи справа", "Labels on the right"),
            Self::First => t("Папки сверху", "Folders on top"),
            Self::Background => t("Фон", "Background"),
            Self::Reset => t("Сбросить параметры сетки", "Reset grid options"),
            Self::Hidden => t("Скрытые файлы", "Hidden files"),
            Self::Preview => t("Панель просмотра", "Preview pane"),
            Self::Path => t("Строка пути", "Path bar"),
            Self::Status => t("Строка состояния", "Status bar"),
        }
    }

    pub fn scale(self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Size => Some((32, 128, 4)),
            Self::Spacing => Some((0, 40, 2)),
            Self::Text => Some((10, 16, 1)),
            _ => None,
        }
    }

    pub fn value(self, p: &Prefs) -> u8 {
        match self {
            Self::Size => p.grid.size,
            Self::Spacing => p.grid.spacing,
            Self::Text => p.grid.text,
            Self::Right => p.grid.right as u8,
            Self::Background => p.grid.background,
            Self::First => p.order.folders_first as u8,
            Self::Hidden => p.order.hidden as u8,
            Self::Preview => p.preview as u8,
            Self::Path => p.path_bar as u8,
            Self::Status => p.status_bar as u8,
            _ => 0,
        }
    }
}

const ROW_H: f32 = 28.5;
pub(super) const BACKGROUNDS: u8 = 5;

/// Centres of the five swatches, used by drawing and hit testing.
pub(super) fn swatch(row: Rect, i: u8) -> f32 {
    row.right() - 11.0 - (BACKGROUNDS - 1 - i) as f32 * 29.0
}

pub(super) fn track(row: Rect) -> Rect {
    Rect::new(row.x + 127.0, row.cy() - 2.0, row.w - 170.0, 4.0)
}

impl Finder {
    pub(super) fn metrics(&self) -> Metrics {
        let room = if self.free_grid.is_some() { f32::INFINITY } else { self.body().w - ROW_SIDE * 2.0 };
        self.prefs.grid.metrics(room)
    }

    pub(super) fn controls(&self) -> &'static [Control] {
        use Control::*;
        match self.shape() {
            View::Icons => &[Sort, Size, Spacing, Text, Right, First, Background, Reset],
            View::List => &[Sort, First, Hidden, Path, Status],
            View::Columns | View::Gallery => &[Sort, First, Hidden, Preview, Path, Status],
        }
    }

    pub(super) fn options_rect(&self) -> Rect {
        let h = self.controls().len() as f32 * ROW_H + 48.0;
        let top = (self.top() + 8.0).min(self.size().1 - h - 12.0);
        Rect::new(16.0, top, 304.0, h)
    }

    pub(super) fn option_row(&self, i: usize) -> Rect {
        let panel = self.options_rect();
        Rect::new(panel.x + 15.0, panel.y + 38.0 + i as f32 * ROW_H, panel.w - 30.0, ROW_H)
    }

    pub(super) fn option_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.controls().len()).find(|i| self.option_row(*i).contains(x, y))
    }

    pub(super) fn toggle_options(&mut self) {
        self.lost();
        self.pointer = input::Pointer::default();
        self.late = None;
        self.end_address();
        self.search.focus = false;
        self.options = if self.options.is_some() { None } else { Some(0) };
        self.dirty.all = true;
    }

    pub(super) fn set_option(&mut self, i: usize, x: Option<f32>, direction: i8) {
        use Control::*;
        let Some(&control) = self.controls().get(i) else { return };
        self.dirty.all |= self.options != Some(i);
        self.options = Some(i);
        let row = self.option_row(i);
        let mut grid = self.prefs.grid;
        if let Some((min, max, step)) = control.scale() {
            let r = track(row);
            let value = x.map_or_else(|| {
                control.value(&self.prefs) as f32 + step as f32 * direction as f32
            }, |x| {
                let fraction = ((x - r.x) / r.w).clamp(0.0, 1.0);
                min as f32 + (fraction * ((max - min) / step) as f32).round() * step as f32
            });
            let into = match control { Size => &mut grid.size, Spacing => &mut grid.spacing, _ => &mut grid.text };
            *into = (value as u8).clamp(min, max);
        } else {
            match control {
                Sort if direction == 0 => {
                    let rows = menus::of_headings(&self.facts());
                    self.acts.push(Act::Menu(rows, row.x + 114.0, row.bottom()));
                }
                Sort => {
                    let all = entry::Sort::ALL;
                    let by = self.prefs.order.by;
                    let i = all.iter().position(|v| *v == by).unwrap_or(0);
                    self.sort_by(all[(i as i32 + direction as i32).rem_euclid(all.len() as i32) as usize]);
                }
                First => self.run(Command::FoldersFirst),
                Hidden => self.run(Command::Hidden),
                Preview => self.run(Command::Preview),
                Path => self.run(Command::PathBar),
                Status => self.run(Command::StatusBar),
                Right => grid.right = !grid.right,
                Background => {
                    let step = if direction < 0 { BACKGROUNDS - 1 } else { 1 };
                    grid.background = if let Some(x) = x {
                        (0..BACKGROUNDS).find(|n| (swatch(row, *n) - x).abs() <= 13.0).unwrap_or(grid.background)
                    } else {
                        (grid.background % BACKGROUNDS + step) % BACKGROUNDS
                    };
                }
                Reset => grid = Grid::default(),
                _ => {}
            }
        }
        if self.prefs.grid != grid {
            self.dirty.all = true;
            self.prefs.grid = grid;
            let col = self.focus_index();
            self.columns[col].reveal = self.columns[col].lead.is_some();
            self.reveal();
        }
    }

    pub(super) fn option_key(&mut self, key: Key, mods: Mods) -> bool {
        let Some(i) = self.options else { return false };
        if mods.ctrl {
            if key == Key::Char('j') {
                self.toggle_options();
                return true;
            }
            self.toggle_options();
            return false;
        }
        let count = self.controls().len();
        let i = i.min(count - 1);
        let next = match key {
            Key::Escape => {
                self.toggle_options();
                return true;
            }
            Key::Up => (i + count - 1) % count,
            Key::Tab if mods.shift => (i + count - 1) % count,
            Key::Down | Key::Tab => (i + 1) % count,
            Key::Home => 0,
            Key::End => count - 1,
            Key::Left | Key::Right | Key::Enter | Key::Char(' ') => {
                let step = match key { Key::Left => -1, Key::Right => 1, _ => 0 };
                self.set_option(i, None, step);
                return true;
            }
            _ => return true,
        };
        self.options = Some(next);
        self.dirty.all = true;
        true
    }
}
