//! Which tiles there are, how large, and in which order. Their places follow from the order: every tile goes to the first
//! room that is large enough for it, row by row. So nothing can overlap, whatever is moved, and a file that somebody has
//! edited by hand still gives a proper grid.

use super::tiles::{ALL, Kind, Size};
use crate::gfx::canvas::Rect;

pub const COLUMNS: usize = 4;
/// Side of the smallest tile, and the room between two.
pub const UNIT: f32 = 63.0;
pub const GAP: f32 = 13.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub kind: Kind,
    pub size: Size,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout(pub Vec<Placed>);

/// A tile and its first cell: column and row.
pub type Spot = (Placed, usize, usize);

/// The room for so many cells in a row.
pub fn span(cells: usize) -> f32 {
    cells as f32 * UNIT + cells.saturating_sub(1) as f32 * GAP
}

/// The place of a tile in a grid that begins at 0.
pub fn rect_of(&(tile, column, row): &Spot) -> Rect {
    let (w, h) = tile.size.cells();
    Rect::new(column as f32 * (UNIT + GAP), row as f32 * (UNIT + GAP), span(w), span(h))
}

impl Default for Layout {
    /// The grid of macOS 26 (scene 101), with what Windows has for it. Stage Manager comes last, so that everything else is
    /// where the Mac has it.
    fn default() -> Layout {
        use Kind::*;
        use Size::*;
        let all = [(Wifi, Wide), (Media, Square), (Bluetooth, Wide), (Share, Wide), (Focus, Wide), (Dark, Small), (Shot, Small), (Overview, Small), (Cast, Small), (Sound, Long), (Display, Long), (Stage, Wide)];
        Layout(all.map(|(kind, size)| Placed { kind, size }).into())
    }
}

/// How the file begins. It is also what is left of it when all tiles are removed.
const HEAD: &str = "# Плитки Пункта управления по порядку / The tiles of Control Center in their order";

impl Layout {
    /// Reads what `text` has written. `None` when that is no arrangement: then the usual one stays. A tile that this
    /// Orchard does not know is left out.
    pub fn parse(text: &str) -> Option<Layout> {
        let mut all: Vec<Placed> = Vec::new();
        let mut any = false;
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty()) {
            any = true;
            if line.starts_with('#') {
                continue;
            }
            let mut words = line.split_whitespace();
            let (word, size) = (words.next()?, words.next()?);
            let size = Size::ALL.into_iter().find(|s| s.word() == size)?;
            let Some(about) = ALL.iter().find(|a| a.word == word) else { continue };
            if about.sizes.contains(&size) && !all.iter().any(|p| p.kind == about.kind) {
                all.push(Placed { kind: about.kind, size });
            }
        }
        any.then_some(Layout(all))
    }

    pub fn text(&self) -> String {
        let line = |p: &Placed| format!("{}\t{}\r\n", p.kind.about().word, p.size.word());
        format!("{HEAD}\r\n") + &self.0.iter().map(line).collect::<String>()
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.0.iter().any(|p| p.kind == kind)
    }

    pub fn size(&self, kind: Kind) -> Option<Size> {
        self.0.iter().find(|p| p.kind == kind).map(|p| p.size)
    }

    /// The places of all tiles that are `seen`, at most `rows` of them high. What has no room is left out.
    pub fn pack(&self, rows: usize, seen: impl Fn(Kind) -> bool) -> Vec<Spot> {
        let mut taken = vec![[false; COLUMNS]; rows];
        let mut all = Vec::with_capacity(self.0.len());
        for p in self.0.iter().filter(|p| seen(p.kind)) {
            let (w, h) = p.size.cells();
            let free = |row: usize, column: usize| (row..row + h).all(|r| taken[r][column..column + w].iter().all(|t| !t));
            let place = (0..(rows + 1).saturating_sub(h)).flat_map(|r| (0..=COLUMNS - w).map(move |c| (r, c))).find(|&(r, c)| free(r, c));
            if let Some((row, column)) = place {
                (row..row + h).for_each(|r| taken[r][column..column + w].fill(true));
                all.push((*p, column, row));
            }
        }
        all
    }

    /// Whether another tile would find room.
    pub fn fits(&self, new: Placed, rows: usize, seen: impl Fn(Kind) -> bool) -> bool {
        let more = Layout(self.0.iter().copied().chain([new]).collect());
        more.pack(rows, |k| seen(k) || k == new.kind).len() > self.pack(rows, seen).len()
    }

    pub fn add(&mut self, new: Placed) {
        if !self.has(new.kind) {
            self.0.push(new);
        }
    }

    pub fn remove(&mut self, kind: Kind) {
        self.0.retain(|p| p.kind != kind);
    }

    pub fn resize(&mut self, kind: Kind, size: Size) {
        self.0.iter_mut().filter(|p| p.kind == kind).for_each(|p| p.size = size);
    }

    /// Puts a tile where its middle comes nearest to a point of the grid; the others give way. As long as another place
    /// is not clearly nearer it stays where it is, so that nothing trembles under a resting hand. Returns whether
    /// anything moved.
    pub fn bring(&mut self, tile: Placed, (x, y): (f32, f32), rows: usize, seen: impl Fn(Kind) -> bool + Copy) -> bool {
        const STAY: f32 = 10.0;
        let old = self.0.iter().position(|p| p.kind == tile.kind);
        let others: Vec<Placed> = self.0.iter().copied().filter(|p| p.kind != tile.kind).collect();
        let far = |i: usize| -> Option<(f32, Layout)> {
            let mut all = others.clone();
            all.insert(i, tile);
            let new = Layout(all);
            let r = new.pack(rows, |k| seen(k) || k == tile.kind).iter().find(|s| s.0.kind == tile.kind).map(rect_of)?;
            Some(((r.cx() - x).hypot(r.cy() - y), new))
        };
        // Several places in the order can lead to the same one in the grid: of those the one that moves the others least.
        let mut best: Option<(f32, usize, Layout)> = None;
        for i in 0..=others.len() {
            let Some((d, new)) = far(i) else { continue };
            let stays = old.map_or(usize::MAX, |o| o.abs_diff(i));
            if best.as_ref().is_none_or(|b| d < b.0 - 0.5 || (d - b.0).abs() <= 0.5 && stays < old.map_or(usize::MAX, |o| o.abs_diff(b.1))) {
                best = Some((d, i, new));
            }
        }
        let Some((d, i, new)) = best else { return false };
        let here = old.and_then(far).map(|f| f.0);
        if old == Some(i) || here.is_some_and(|h| h <= d + STAY) {
            return false;
        }
        *self = new;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: usize = 10;

    fn places(l: &Layout) -> Vec<(Kind, usize, usize)> {
        l.pack(ROWS, |_| true).iter().map(|s| (s.0.kind, s.1, s.2)).collect()
    }

    fn check(l: &Layout, rows: usize) {
        let all: Vec<Rect> = l.pack(rows, |_| true).iter().map(rect_of).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.x >= 0.0 && a.right() <= span(COLUMNS) && a.bottom() <= span(rows));
            assert!(all[..i].iter().all(|b| a.right() < b.x || b.right() < a.x || a.bottom() < b.y || b.bottom() < a.y), "{l:?}");
        }
    }

    #[test]
    fn the_usual_grid_is_the_one_of_the_mac() {
        use Kind::*;
        let want = [(Wifi, 0, 0), (Media, 2, 0), (Bluetooth, 0, 1), (Share, 0, 2), (Focus, 2, 2), (Dark, 0, 3), (Shot, 1, 3), (Overview, 2, 3), (Cast, 3, 3), (Sound, 0, 4), (Display, 0, 5), (Stage, 0, 6)];
        assert_eq!(places(&Layout::default()), want);
        // Without a loudspeaker the others close up.
        let l = Layout::default().pack(ROWS, |k| k != Sound);
        assert_eq!(l.last().map(|s| (s.0.kind, s.2)), Some((Stage, 5)));
    }

    #[test]
    fn it_is_read_as_it_was_written() {
        let mut l = Layout::default();
        l.resize(Kind::Sound, Size::Wide);
        l.remove(Kind::Cast);
        l.add(Placed { kind: Kind::Timer, size: Size::Square });
        assert_eq!(Layout::parse(&l.text()), Some(l));
        assert_eq!(Layout::parse(&Layout(Vec::new()).text()), Some(Layout(Vec::new())), "everything can be removed");
    }

    #[test]
    fn a_broken_file_gives_the_usual_grid() {
        for text in ["", "\r\n \n", "wifi", "wifi\thuge", "wifi wide\n\u{fffd}\u{fffd}\u{fffd}\u{1}", "{\"tiles\": []}"] {
            assert_eq!(Layout::parse(text), None, "{text:?}");
        }
        // A tile from a newer Orchard, one that is there twice, and a size that a tile does not have.
        let l = Layout::parse("\u{feff}wifi wide\r\nteleport small\r\nwifi small\r\nsound square\r\ndark\tsmall\r\n").unwrap();
        assert_eq!(l.0, [Placed { kind: Kind::Wifi, size: Size::Wide }, Placed { kind: Kind::Dark, size: Size::Small }]);
    }

    #[test]
    fn a_tile_goes_where_it_is_brought_and_the_others_give_way() {
        let mut l = Layout::default();
        let dark = Placed { kind: Kind::Dark, size: Size::Small };
        // From the first place of its row to the last one.
        assert!(l.bring(dark, (3.0 * 76.0 + 31.0, 3.0 * 76.0 + 31.0), ROWS, |_| true));
        assert_eq!(&places(&l)[5..9], [(Kind::Shot, 0, 3), (Kind::Overview, 1, 3), (Kind::Cast, 2, 3), (Kind::Dark, 3, 3)]);
        // A hand that moves a little changes nothing.
        let before = l.clone();
        for (dx, dy) in [(0.0, 0.0), (6.0, -4.0), (-30.0, 0.0), (-36.0, 8.0)] {
            assert!(!l.bring(dark, (3.0 * 76.0 + 31.0 + dx, 3.0 * 76.0 + 31.0 + dy), ROWS, |_| true), "{dx} {dy}");
        }
        assert_eq!(l, before);
        // The long one for sound to the very top.
        assert!(l.bring(Placed { kind: Kind::Sound, size: Size::Long }, (145.0, 20.0), ROWS, |_| true));
        assert_eq!((places(&l)[0], places(&l)[1]), ((Kind::Sound, 0, 0), (Kind::Wifi, 0, 1)));
        check(&l, ROWS);
        // Something new in the middle of it all.
        assert!(l.bring(Placed { kind: Kind::Lock, size: Size::Small }, (31.0, 4.0 * 76.0 + 31.0), ROWS, |_| true));
        assert!(places(&l).contains(&(Kind::Lock, 0, 4)), "{:?}", places(&l));
        check(&l, ROWS);
    }

    #[test]
    fn whatever_is_done_nothing_overlaps() {
        // The same numbers every time, but no order in them.
        let mut seed = 7u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        let mut l = Layout::default();
        for _ in 0..2000 {
            let a = &ALL[next(ALL.len())];
            let size = a.sizes[next(a.sizes.len())];
            match next(4) {
                0 => l.add(Placed { kind: a.kind, size }),
                1 if next(3) == 0 => l.remove(a.kind),
                2 => l.resize(a.kind, size),
                _ => {
                    l.bring(Placed { kind: a.kind, size: l.size(a.kind).unwrap_or(size) }, (next(290) as f32, next(700) as f32), ROWS, |_| true);
                }
            }
            check(&l, ROWS);
        }
        assert_eq!(Layout::parse(&l.text()), Some(l));
    }

    #[test]
    fn a_full_grid_takes_nothing_more() {
        let l = Layout::default();
        let new = Placed { kind: Kind::Timer, size: Size::Small };
        assert!(!l.fits(new, 6, |_| true) && l.fits(new, 7, |_| true) && l.fits(new, 6, |k| k != Kind::Display));
        assert_eq!(l.pack(6, |_| true).len(), 11, "on a lower display the last one is not seen, but it is not lost");
        check(&l, 5);
        assert!(l.pack(0, |_| true).is_empty());
    }
}
