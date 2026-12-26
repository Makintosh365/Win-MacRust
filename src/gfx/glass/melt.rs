//! One plate of glass and drops that run into it, as the shapes of Spotlight do when they become a panel.
//!
//! The plate may be most of a screen high and change its size with every frame. So what lies behind its middle is
//! worked out once, for the whole window, and a frame only draws the outline and the shadow.

use super::{Glass, Pane, lit};
use crate::gfx::canvas::{Canvas, Rect, Shape, over};

/// The glass as it is away from every edge, for a whole canvas.
pub struct Flat(Canvas);

impl Flat {
    pub fn new(pane: &Pane, w: i32, h: i32) -> Flat {
        let mut c = Canvas::new(w, h);
        c.bands(4, |band, first| {
            for (y, row) in band.px.chunks_exact_mut(band.w as usize).enumerate() {
                pane.back.sample_row(0.5, (first as usize + y) as f32 + 0.5, row, 0.0, 1.0);
            }
        });
        Flat(c)
    }
}

/// The distance to a rectangle with plain round corners: close to that of the real outline and quick to work out.
fn rough(r: &Rect, radius: f32, x: f32, y: f32) -> f32 {
    let (qx, qy) = ((x - r.cx()).abs() - r.w * 0.5 + radius, (y - r.cy()).abs() - r.h * 0.5 + radius);
    if qx <= 0.0 || qy <= 0.0 { qx.max(qy) - radius } else { (qx * qx + qy * qy).sqrt() - radius }
}

/// Outlines that flow into each other within `soft` of each other. The first one is the plate.
struct Melt {
    shapes: Vec<Shape>,
    radii: Vec<f32>,
    soft: f32,
}

type Edge = (f32, f32, f32);

impl Melt {
    /// Joins two distances with their normals. Outlines that run side by side only cover each other; where they face
    /// each other a bridge grows between them.
    fn join(&self, a: Edge, b: Edge) -> Edge {
        let soft = self.soft * (1.0 - a.1 * b.1 - a.2 * b.2).clamp(0.0, 1.0);
        if (a.0 - b.0).abs() >= soft {
            return if a.0 < b.0 { a } else { b };
        }
        let h = 0.5 + 0.5 * (b.0 - a.0) / soft;
        let mix = |p: f32, q: f32| q + (p - q) * h;
        let (nx, ny) = (mix(a.1, b.1), mix(a.2, b.2));
        let n = (nx * nx + ny * ny).sqrt();
        let (nx, ny) = if n > 0.05 { (nx / n, ny / n) } else { (0.0, 0.0) };
        (mix(a.0, b.0) - soft * h * (1.0 - h), nx, ny)
    }

    /// `near` is the rough distance to all of it: outlines much further away have no part in it.
    fn at(&self, x: f32, y: f32, near: f32) -> Edge {
        let far = near + self.soft + 6.0;
        let close = |(s, r): (&Shape, &f32)| (rough(&s.rect, *r, x, y) <= far).then(|| s.at(x, y));
        self.shapes.iter().zip(&self.radii).filter_map(close).reduce(|a, b| self.join(a, b)).unwrap_or((near, 0.0, 0.0))
    }

    /// As `at`, but only roughly and without the normal, for what is only a shadow.
    fn rough(&self, x: f32, y: f32) -> f32 {
        self.shapes.iter().zip(&self.radii).map(|(s, r)| rough(&s.rect, *r, x, y)).fold(1e6, f32::min)
    }
}

/// Draws a plate and round drops next to it (`soft` is how far apart they still run together) with the shadow of the
/// glass, over whatever was on the canvas down to `rows`. `flat` is this glass for the whole canvas. What is already
/// there and still right is left alone: above the row `keep.0` that is everything up to the column `keep.1`.
#[allow(clippy::too_many_arguments)]
pub fn draw(c: &mut Canvas, rect: Rect, radius: f32, drops: &[Rect], soft: f32, pane: &Pane, flat: &Flat, keep: (i32, i32), rows: i32, k: f32) {
    let g = &pane.glass;
    let (radius, soft) = (radius.min(rect.h * 0.5).max(1.0), if drops.is_empty() { 0.0 } else { soft });
    let whole = std::iter::once((rect, radius)).chain(drops.iter().map(|d| (*d, d.w.min(d.h) * 0.5)));
    let melt = Melt { shapes: whole.clone().map(|(r, q)| Shape::new(r, q)).collect(), radii: whole.map(|(r, q)| if q < r.h * 0.499 { q * 1.1 } else { q }).collect(), soft };
    let (depth, reach, dy) = (g.depth * k, g.shadow_blur * 2.0 * k, g.shadow_y * k);
    let dark = |cast: f32| shade(cast / reach) * g.shadow * 255.0;
    // Soft shadows of things next to each other add up, but never to more than one. That of a drop is thinner.
    let shadow = |x: f32, y: f32| {
        let one = |(i, (s, r)): (usize, (&Shape, &f32))| shade(rough(&s.rect, *r, x, y - dy) / reach) * if i == 0 { 1.0 } else { 0.75 };
        melt.shapes.iter().zip(&melt.radii).enumerate().map(one).sum::<f32>().min(1.0) * g.shadow * 255.0
    };
    // The glass at a place on or near an edge, over its own shadow.
    let glass = |edge: Edge, cover: f32, shadow: f32, x: f32, y: f32| {
        let mut p = [0, 0, 0, (shadow * (1.0 - cover) + 0.5) as u8];
        if cover > 0.0 {
            let (push, shine) = bend(g, k, edge);
            let [b, g, r] = lit(pane.back.sample(x - edge.1 * push, y - edge.2 * push), shine).map(|v| v * cover);
            over(&mut p, b, g, r, 255.0 * cover);
        }
        p
    };
    // Off the outline by more than this the rough distance is as good as the exact one.
    let doubt = radius * 0.2 + 2.0;
    let pixel = |flat: [u8; 4], x: f32, y: f32, soft: f32| {
        let near = melt.rough(x, y);
        // A bridge reaches out of the outlines, and its light into them.
        let bridged = near.abs() < soft;
        if near > doubt && !bridged {
            return [0, 0, 0, (shadow(x, y) + 0.5) as u8];
        }
        if near < -(depth + doubt) && !bridged {
            return flat;
        }
        let edge = melt.at(x, y, near);
        if edge.0 <= -depth {
            return flat;
        }
        let cover = (0.5 - edge.0).clamp(0.0, 1.0);
        glass(edge, cover, if cover < 1.0 { shadow(x, y) } else { 0.0 }, x, y)
    };
    let all = drops.iter().fold(rect, |a, r| {
        let (x, y) = (a.x.min(r.x), a.y.min(r.y));
        Rect::new(x, y, a.right().max(r.right()) - x, a.bottom().max(r.bottom()) - y)
    });
    let (x0, y0, x1, y1) = c.span(Rect::new(all.x, all.y - reach, all.w, all.h + dy + 2.0 * reach).grow(1.0));
    let (x0, x1) = ((x0 as f32 - reach).max(0.0) as i32, ((x1 as f32 + reach) as i32).min(c.w));
    let w = c.w as usize;
    let round = radius * 1.28 + 1.0;
    let (first, last) = straight(rect, radius, dy);
    let near_drops = |py: f32| drops.iter().any(|d| py > d.y - reach - soft && py < d.bottom() + dy + reach + soft);
    // Between the corners the sides look the same in every row, but for what lies behind them.
    type Column = (i32, Edge, f32, f32);
    let one = |y: i32, row: &mut [[u8; 4]], sides: &mut Option<Vec<Column>>| {
        let lo = if y < keep.0 { keep.1.clamp(0, w as i32) } else { 0 };
        if y < y0 || y >= y1 {
            row[lo as usize..].fill([0; 4]);
            return;
        }
        let py = y as f32 + 0.5;
        let with_drops = near_drops(py);
        let x1 = if with_drops { x1 } else { x1.min((rect.right() + reach).ceil() as i32) };
        row[lo.min(x0) as usize..x0 as usize].fill([0; 4]);
        row[lo.max(x1) as usize..].fill([0; 4]);
        let back = &flat.0.px[y as usize * w..(y as usize + 1) * w];
        let upright = py > first && py < last;
        let side = if upright { depth } else { round.max(depth) } + 1.0;
        let a = ((rect.x + side).ceil() as i32).clamp(x0, x1);
        let mut b = ((rect.right() - side).floor() as i32).clamp(a, x1);
        if with_drops {
            let nearest = drops.iter().map(|d| d.x).fold(f32::MAX, f32::min) - soft - reach;
            b = b.min(nearest as i32).max(a);
        }
        if upright && !with_drops {
            let sides = sides.get_or_insert_with(|| {
                let column = |x: i32| {
                    let edge = melt.shapes[0].at(x as f32 + 0.5, py);
                    (x, edge, (0.5 - edge.0).clamp(0.0, 1.0), dark(rough(&rect, melt.radii[0], x as f32 + 0.5, py)))
                };
                (x0..a).chain(b..x1).map(column).collect()
            });
            for &(x, edge, cover, shadow) in sides.iter().filter(|s| s.0 >= lo) {
                row[x as usize] = if edge.0 <= -depth { back[x as usize] } else { glass(edge, cover, shadow, x as f32 + 0.5, py) };
            }
        } else {
            for x in (x0.max(lo)..a).chain(b.max(lo)..x1) {
                row[x as usize] = pixel(back[x as usize], x as f32 + 0.5, py, if with_drops { soft } else { 0.0 });
            }
        }
        let a = a.max(lo);
        if b <= a {
            return;
        }
        // Between the corners a whole row has the same edge.
        let (row, back) = (&mut row[a as usize..b as usize], &back[a as usize..b as usize]);
        let edge = melt.shapes[0].at(rect.cx(), py);
        let cover = (0.5 - edge.0).clamp(0.0, 1.0);
        if edge.0 <= -depth {
            row.copy_from_slice(back);
            return;
        }
        let shadow = if cover < 1.0 { dark(rough(&rect, melt.radii[0], rect.cx(), py - dy)) * (1.0 - cover) } else { 0.0 };
        row.fill([0, 0, 0, (shadow + 0.5) as u8]);
        if cover > 0.0 {
            let (push, shine) = bend(g, k, (edge.0, 0.0, edge.2));
            pane.back.sample_row(a as f32 + 0.5, py - edge.2 * push, row, shine, cover);
        }
    };
    let (from, to) = (if keep.1 < c.w { 0 } else { keep.0.max(0) }, rows.min(c.h));
    if from >= to {
        return;
    }
    // One thread would need most of the time that a frame has, so three share the work evenly.
    let work = |y: i32| match y as f32 {
        y if near_drops(y) => 10,
        y if y > first && y < last => 1,
        _ => 4,
    };
    let all: i32 = (from..to).map(work).sum();
    let cut = |part: i32| {
        let mut done = 0;
        (from..to).find(|y| (done += work(*y), done * 3 >= all * part).1).unwrap_or(to)
    };
    let (second, third) = (cut(1), cut(2));
    let draw = |from: i32, band: &mut [[u8; 4]]| {
        let mut sides = None;
        band.chunks_exact_mut(w).enumerate().for_each(|(i, row)| one(from + i as i32, row, &mut sides));
    };
    let band = &mut c.px[from as usize * w..to as usize * w];
    crate::gfx::canvas::draw_rows(band, w as i32, 3, |i| (if i == 1 { second } else { third }) - from,
        |rows, y| draw(from + y, rows.px));
}

/// The heights between which the sides of a plate and its shadow are upright: there a row does not change when only the
/// lower edge moves.
pub fn straight(rect: Rect, radius: f32, dy: f32) -> (f32, f32) {
    let round = radius * 1.28 + 1.0;
    (rect.y + round + dy, rect.bottom() - round)
}

/// The part of a shadow that is left at a distance from the edge of what casts it, from -1 to 1. A soft shadow is half
/// as dark right at the edge.
#[inline]
fn shade(off: f32) -> f32 {
    let t = (0.5 - 0.5 * off).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the edge bends what is behind it, and how much light it catches; the same as for every other plate.
#[inline]
fn bend(g: &Glass, k: f32, (d, nx, ny): Edge) -> (f32, f32) {
    let depth = g.depth * k;
    let t = (1.0 + d / depth).clamp(0.0, 1.0);
    let facing = -(nx * 0.55 + ny * 0.835);
    let ring = (1.0 + (d + 0.5) / k.max(1.0)).clamp(0.0, 1.0);
    let glow = (1.0 + d / (depth * 0.8)).clamp(0.0, 1.0);
    let (near, far) = (facing.max(0.0), (-facing).max(0.0));
    let shine = ring * (0.22 + 0.78 * near * near + 0.5 * far * far * far) * g.rim + glow * glow * 0.10 * g.rim * facing.abs();
    (g.bend * k * t * t * t, shine.min(1.0))
}

/// Takes away what was drawn on a plate beyond its outline or above `top`: there `c` becomes again what `under` is.
/// `edge` is how much of the rim stays free as well.
pub fn keep_inside(c: &mut Canvas, under: &Canvas, rect: Rect, radius: f32, top: f32, edge: f32, rows: i32) {
    let shape = Shape::new(rect, radius);
    let w = c.w as usize;
    let inner = rect.grow(-edge);
    let round = radius * 1.28 + 1.0;
    for y in 0..rows.min(c.h) {
        let py = y as f32 + 0.5;
        let from = y as usize * w;
        let (row, old) = (&mut c.px[from..from + w], &under.px[from..from + w]);
        if py < top || py > inner.bottom() + 0.5 {
            row.copy_from_slice(old);
            continue;
        }
        let side = if py > rect.y + round && py < rect.bottom() - round { edge + 1.0 } else { round };
        let a = ((rect.x + side).ceil() as i32).clamp(0, c.w) as usize;
        let b = ((rect.right() - side).floor() as i32).clamp(a as i32, c.w) as usize;
        // Most rows are entirely inside the plate. Compare both side strips
        // in bulk before measuring and blending any of their pixels.
        if row[..a] == old[..a] && row[b..] == old[b..] {
            continue;
        }
        for x in (0..a).chain(b..w) {
            if row[x] == old[x] {
                continue;
            }
            let k = (0.5 - edge - shape.at(x as f32 + 0.5, py).0).clamp(0.0, 1.0);
            if k < 1.0 {
                row[x] = std::array::from_fn(|i| (old[x][i] as f32 + (row[x][i] as f32 - old[x][i] as f32) * k + 0.5) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::glass::{Backdrop, plate};

    fn pane(shadow: f32) -> Pane {
        let px: Vec<[u8; 4]> = (0..300 * 260).map(|i| [(i % 300 / 2) as u8 + 40, (i / 300 / 2) as u8 + 30, 90, 255]).collect();
        let glass = Glass { shadow, ..Glass::menu(false) };
        Pane::new(glass, &Backdrop::new(300, 260, &px, 9.0))
    }

    #[test]
    fn alone_it_is_the_same_plate_as_any_other() {
        let pane = pane(0.0);
        let r = Rect::new(60.3, 50.0, 180.0, 130.4);
        let (mut a, mut b) = (Canvas::new(300, 260), Canvas::new(300, 260));
        plate(&mut a, r, 28.0, &pane, (0.0, 0.0), 1.0);
        draw(&mut b, r, 28.0, &[], 0.0, &pane, &Flat::new(&pane, 300, 260), (0, 0), 260, 1.0);
        let off = a.px.iter().zip(&b.px).flat_map(|(p, q)| (0..4).map(|i| p[i].abs_diff(q[i]))).max();
        assert!(off <= Some(4), "{off:?}");
    }

    #[test]
    fn the_shadow_has_no_seams() {
        let pane = pane(0.3);
        let mut c = Canvas::new(300, 260);
        draw(&mut c, Rect::new(70.0, 50.0, 160.0, 150.0), 28.0, &[], 0.0, &pane, &Flat::new(&pane, 300, 260), (0, 0), 260, 1.0);
        for y in 0..259 {
            for x in (0..68).chain(232..299) {
                let at = |x: usize, y: usize| c.px[y * 300 + x][3];
                assert!(at(x, y).abs_diff(at(x + 1, y)) <= 3 && at(x, y).abs_diff(at(x, y + 1)) <= 3, "{x} {y}");
            }
        }
    }

    #[test]
    fn drops_only_run_together_when_they_are_soft() {
        let pane = pane(0.0);
        let flat = Flat::new(&pane, 300, 260);
        let (plate, drop) = (Rect::new(20.0, 50.0, 150.0, 56.0), Rect::new(180.0, 50.0, 56.0, 56.0));
        // In the middle of the gap between the two, and on the line above both.
        let between = |soft: f32| {
            let mut c = Canvas::new(300, 260);
            draw(&mut c, plate, 28.0, &[drop], soft, &pane, &flat, (0, 0), 260, 1.0);
            (c.px[78 * 300 + 175][3], c.px[47 * 300 + 175][3], c.px[47 * 300 + 120][3])
        };
        assert_eq!(between(0.0), (0, 0, 0));
        assert_eq!(between(24.0), (255, 0, 0), "a bridge, and no hump above it");
    }

    #[test]
    fn what_is_kept_is_what_would_be_drawn() {
        let pane = pane(0.3);
        let flat = Flat::new(&pane, 300, 260);
        let small = Rect::new(60.0, 40.0, 120.0, 120.5);
        for (large, keep) in [(Rect { h: 160.0, ..small }, (straight(small, 28.0, 0.0).1 as i32, 300)), (Rect { w: 150.0, h: 160.0, ..small }, (straight(small, 28.0, 0.0).1 as i32, (180.0 - 37.0) as i32))] {
            let (mut a, mut b) = (Canvas::new(300, 260), Canvas::new(300, 260));
            for (from, to) in [(small, large), (large, small)] {
                draw(&mut a, from, 28.0, &[], 0.0, &pane, &flat, (0, 0), 260, 1.0);
                draw(&mut a, to, 28.0, &[], 0.0, &pane, &flat, keep, 260, 1.0);
                draw(&mut b, to, 28.0, &[], 0.0, &pane, &flat, (0, 0), 260, 1.0);
                assert!(a.px == b.px);
            }
        }
    }

    #[test]
    fn what_is_drawn_stays_on_the_plate() {
        let (mut c, under) = (Canvas::new(100, 100), Canvas::new(100, 100));
        c.px.fill([9, 9, 9, 255]);
        let r = Rect::new(10.0, 10.0, 80.0, 70.0);
        keep_inside(&mut c, &under, r, 20.0, 30.0, 1.0, 100);
        let there = |x: usize, y: usize| c.px[y * 100 + x][3];
        assert_eq!((there(50, 29), there(50, 31), there(50, 78), there(50, 80)), (0, 255, 255, 0));
        assert_eq!((there(10, 50), there(12, 50), there(88, 50), there(90, 50)), (0, 255, 255, 0));
        assert_eq!((there(12, 77), there(88, 77)), (0, 0), "the corners are round");
    }
}
