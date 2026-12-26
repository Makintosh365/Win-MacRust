//! Folders in the Dock: how one is shown there, and what opens over it, a fan or a grid. The third way, a list, is a
//! menu.
//!
//! The measures are from two recordings of macOS 26: "Your Mac Dock Can Do More Than Just Open Apps" (the fan) and
//! "Here's How To Replace Launchpad" (the grid), scenes fan1 to fan4 and grid1 to grid5 of the description.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::t;
use crate::gfx::bitmap::{BODY, Bitmap};
use crate::gfx::canvas::{Canvas, Pixels, Rect, Rgba};

/// How a folder shows what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Auto,
    Fan,
    Grid,
    List,
}

/// What comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Added,
    Changed,
    Kind,
}

impl View {
    pub const ALL: [View; 4] = [View::Fan, View::Grid, View::List, View::Auto];

    pub fn title(self) -> &'static str {
        match self {
            View::Auto => t("Автоматически", "Automatic"),
            View::Fan => t("Веер", "Fan"),
            View::Grid => t("Сетка", "Grid"),
            View::List => t("Список", "List"),
        }
    }

    /// The word for it in the file with the folders.
    pub fn word(self) -> &'static str {
        ["auto", "fan", "grid", "list"][self as usize]
    }

    /// Those that can be chosen. With the Dock at a side there is no fan.
    pub fn at(upright: bool) -> impl Iterator<Item = View> {
        View::ALL.into_iter().filter(move |v| !upright || *v != View::Fan)
    }

    /// What a view comes to there.
    pub fn placed(self, upright: bool) -> View {
        if upright && self == View::Fan { View::Grid } else { self }
    }

    /// What it comes to for so many things. A fan is only good for a few.
    pub fn settled(self, things: usize) -> View {
        match self {
            View::Auto if things <= 9 => View::Fan,
            View::Auto => View::Grid,
            v => v,
        }
    }
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Name, Sort::Added, Sort::Changed, Sort::Kind];

    pub fn title(self) -> &'static str {
        match self {
            Sort::Name => t("Имя", "Name"),
            Sort::Added => t("Дата добавления", "Date Added"),
            Sort::Changed => t("Дата изменения", "Date Modified"),
            Sort::Kind => t("Тип", "Kind"),
        }
    }

    pub fn word(self) -> &'static str {
        ["name", "added", "changed", "kind"][self as usize]
    }
}

/// A folder that is kept in the Dock, or a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    pub path: PathBuf,
    pub view: View,
    pub sort: Sort,
    /// Whether its icon is the pile of what is in it and not a folder.
    pub pile: bool,
}

/// With this in front of its path a folder has a key among the icons of the Dock.
const KEY: &str = "folder:";

impl Shelf {
    /// One that was just put into the Dock.
    pub fn new(path: PathBuf) -> Shelf {
        Shelf { path, view: View::Auto, sort: Sort::Name, pile: true }
    }

    pub fn key(&self) -> String {
        format!("{KEY}{}", self.path.display())
    }

    pub fn is_key(key: &str) -> bool {
        key.starts_with(KEY)
    }

    pub fn name(&self) -> String {
        name_of(&self.path)
    }
}

/// How a file is called where it is shown. A shortcut does not show that it is one.
pub fn name_of(path: &Path) -> String {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    match name.len().checked_sub(4).filter(|i| name.is_char_boundary(*i)) {
        Some(i) if i > 0 && [".lnk", ".url"].contains(&name[i..].to_lowercase().as_str()) => name[..i].into(),
        _ => name,
    }
}

/// Something in a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
}

/// The pile in the Dock: the first three things of a folder, each one a little higher than the one in front of it.
pub fn pile(first: &[Arc<Bitmap>]) -> Bitmap {
    const SIDE: f32 = 256.0;
    let mut c = Canvas::new(SIDE as i32, SIDE as i32);
    let ground = SIDE * (1.0 + BODY) * 0.5 + 5.0;
    let room = SIDE * 0.80;
    for (i, b) in first.iter().take(3).enumerate().rev() {
        let r = fitted(b, room);
        let up = [0.0, 0.10, 0.15][i] * SIDE;
        let r = Rect::new((SIDE - r.w) * 0.5, ground - r.h - up, r.w, r.h);
        // What is behind is as high as what is in front, or it would not be seen.
        let front = first.first().filter(|_| i > 0).map_or(0.0, |f| fitted(f, room).h - r.h);
        let r = r.shift(0.0, -front.max(0.0));
        if is_sheet(b) {
            c.shadow(r, 4.0, 7.0, 3.0, 0.20);
        }
        c.image(r, b, 1.0, 0.0);
    }
    Bitmap::from_canvas(c)
}

/// Something is on its way into a folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    /// How much of it is there, from 0 to 1. Mostly nobody knows: a browser keeps the whole size to itself.
    pub share: Option<f32>,
    /// Goes up whenever more has come.
    pub beat: u32,
}

/// The bar under the icon of a folder, as parts of the icon: how wide, how high, and how far its middle is below the cell.
const BAR: (f32, f32, f32) = (0.80, 0.105, 0.045);
/// Without a share a piece of it this long goes along the bar, by so much for every beat.
const PIECE: f32 = 0.30;
const PACE: f32 = 0.085;

/// The part of the bar that is filled, both ends from 0 to 1. The piece leaves at one end before it comes in at the other.
fn filled(load: Load) -> (f32, f32) {
    match load.share {
        Some(s) => (0.0, s.clamp(0.0, 1.0)),
        None => {
            let at = (load.beat as f32 * PACE) % (1.0 + PIECE);
            ((at - PIECE).max(0.0), at.min(1.0))
        }
    }
}

/// Draws the bar under an icon whose cell is `cell`, in pixels: a dark line around a light ground that fills with dark
/// from the left (chapter "Downloads", resize1). It moves with every beat and not in between: a download may take hours,
/// and the Dock is drawn anew for every step.
pub fn paint_load(c: &mut Canvas<impl Pixels>, cell: Rect, load: Load, k: f32) {
    let (w, h) = (cell.w * BAR.0, (cell.w * BAR.1).max(4.0 * k));
    let r = Rect::new(cell.cx() - w * 0.5, cell.bottom() + cell.w * BAR.2 - h * 0.5, w, h);
    c.fill(r, h * 0.5, Rgba::BLACK.alpha(0.52));
    let inner = r.grow(-k.max(1.0));
    c.fill(inner, inner.h * 0.5, Rgba::hex(0xf2f2f4).alpha(0.94));
    let (from, to) = filled(load);
    // Never shorter than its round ends, or nothing could be seen of the first percent.
    let (x0, x1) = (inner.x + inner.w * from, (inner.x + inner.w * to).max(inner.x + inner.w * from + inner.h).min(inner.right()));
    c.fill(Rect::new(x0, inner.y, x1 - x0, inner.h), inner.h * 0.5, Rgba::hex(0x3a3a3e));
}

/// Whether a picture fills all of its frame, as a photograph does. Icons do not, and bring a shadow of their own.
pub fn is_sheet(b: &Bitmap) -> bool {
    let l = b.full();
    let at = |x: f32, y: f32| l.px[(y * (l.h - 1) as f32) as usize * l.w + (x * (l.w - 1) as f32) as usize][3];
    [(0.08, 0.02), (0.92, 0.02), (0.08, 0.98), (0.92, 0.98), (0.02, 0.5), (0.98, 0.5)].iter().all(|p| at(p.0, p.1) > 200)
}

/// As large as fits into a square, with its corner at zero.
pub fn fitted(b: &Bitmap, side: f32) -> Rect {
    let l = b.full();
    let k = side / l.w.max(l.h).max(1) as f32;
    Rect::new(0.0, 0.0, l.w as f32 * k, l.h as f32 * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_that_are_shown() {
        assert_eq!(name_of(Path::new("C:\\a\\Игра.lnk")), "Игра");
        assert_eq!(name_of(Path::new("C:\\a\\Bergen_Harbour.jpg")), "Bergen_Harbour.jpg");
        assert_eq!((name_of(Path::new("D:\\")), name_of(Path::new("C:\\ё.л"))), ("D:\\".to_string(), "ё.л".to_string()));
    }

    #[test]
    fn a_few_things_make_a_fan_and_many_a_grid() {
        assert_eq!((View::Auto.settled(9), View::Auto.settled(10), View::List.settled(3)), (View::Fan, View::Grid, View::List));
    }

    #[test]
    fn a_bar_only_shows_a_share_that_is_known() {
        let (cell, k) = (Rect::new(20.0, 10.0, 84.0, 84.0), 1.5);
        let dark = |load: Load| {
            let mut c = Canvas::new(124, 110);
            paint_load(&mut c, cell, load, k);
            let y = (cell.bottom() + 84.0 * BAR.2) as i32;
            let row: Vec<usize> = c.row(y).iter().enumerate().filter(|(_, p)| p[3] == 255 && p[0] < 90).map(|p| p.0).collect();
            row.first().copied().zip(row.last().copied())
        };
        let (from, to) = dark(Load { share: Some(0.5), beat: 0 }).unwrap();
        assert!(from < 34 && (58..66).contains(&to), "{from} {to}");
        assert!(dark(Load { share: Some(0.0), beat: 7 }).is_some_and(|d| d.1 < 40));
        // Without one a piece goes from the left to the right, and comes back at the left.
        let at = |beat| filled(Load { share: None, beat });
        assert!((0..10).all(|b| at(b + 1).1 >= at(b).1) && at(5).0 > at(3).0);
        assert!((0..200).all(|b| (0.0..=1.0).contains(&at(b).0) && at(b).0 <= at(b).1 && at(b).1 - at(b).0 <= PIECE + 0.001));
        assert!((0..200).filter(|b| at(*b).1 < at(b - (*b > 0) as u32).1).count() > 5);
    }

    #[test]
    fn what_is_behind_looks_out_above() {
        let of = |w: usize, h: usize, v: u8| Arc::new(Bitmap::new(w, h, vec![[v, v, v, 255]; w * h]));
        let p = pile(&[of(90, 120, 10), of(120, 80, 120), of(90, 120, 240)]);
        let at = |y: usize| p.full().px[y * 256 + 128];
        let seen: Vec<u8> = (0..256).map(at).filter(|p| p[3] == 255).map(|p| p[0]).collect();
        // From the top: the last one, the one before it, and the first in front of both.
        assert!(seen.first().is_some_and(|v| *v > 200) && seen.contains(&120) && seen.last().is_some_and(|v| *v < 20), "{seen:?}");
    }
}
