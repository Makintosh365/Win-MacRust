//! The pixels of one window: premultiplied BGRA, the format Windows wants for a layered window.
//! All lengths here are in physical pixels.

use super::bitmap::Bitmap;

/// A colour that is not premultiplied, every part from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub const WHITE: Rgba = Rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Rgba = Rgba(0.0, 0.0, 0.0, 1.0);

    pub const fn hex(rgb: u32) -> Rgba {
        Rgba(((rgb >> 16) & 255) as f32 / 255.0, ((rgb >> 8) & 255) as f32 / 255.0, (rgb & 255) as f32 / 255.0, 1.0)
    }

    pub fn alpha(self, a: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, self.3 * a)
    }

    pub fn mix(self, o: Rgba, t: f32) -> Rgba {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Rgba(l(self.0, o.0), l(self.1, o.1), l(self.2, o.2), l(self.3, o.3))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn grow(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    /// The smallest one with both in it.
    pub fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn shift(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn scale(&self, k: f32) -> Rect {
        Rect::new(self.x * k, self.y * k, self.w * k, self.h * k)
    }
}

/// The outline of a rounded rectangle with the continuous corners of macOS: a superellipse instead of an arc, so the
/// straight edge flows into the corner.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub rect: Rect,
    reach: f32,
    power: f32,
    tail: Option<Tail>,
}

/// A small point on the lower edge of a bubble, which shows what the bubble belongs to. With a depth below zero it is on
/// the upper edge and points up.
#[derive(Clone, Copy, Debug)]
pub struct Tail {
    /// The column of its tip, half of its width where it leaves the edge, and how far it sticks out.
    pub x: f32,
    pub half: f32,
    pub depth: f32,
}

impl Tail {
    pub fn scale(&self, k: f32) -> Tail {
        Tail { x: self.x * k, half: self.half * k, depth: self.depth * k }
    }

    pub fn shift(&self, dx: f32) -> Tail {
        Tail { x: self.x + dx, ..*self }
    }

    /// The columns it takes up, from `x0` to `x1` at most.
    pub fn columns(&self, x0: i32, x1: i32) -> (i32, i32) {
        (((self.x - self.half).floor() as i32 - 1).clamp(x0, x1), ((self.x + self.half).ceil() as i32 + 1).clamp(x0, x1))
    }

    /// How far it sticks out at a column, and how steep it is there. It flows out of the edge and has a round tip.
    fn at(&self, x: f32) -> (f32, f32) {
        const TIP: f32 = 0.10;
        let u = (x - self.x) / self.half;
        if u.abs() >= 1.0 {
            return (0.0, 0.0);
        }
        let (long, root) = ((1.0 + TIP * TIP).sqrt() - TIP, (u * u + TIP * TIP).sqrt());
        let s = (root - TIP) / long;
        let steep = -(1.0 - s) * (1.0 + 3.0 * s) * (u / root) / long;
        (self.depth * (1.0 - s) * (1.0 - s) * (1.0 + s), steep * self.depth / self.half)
    }
}

impl Shape {
    pub fn new(rect: Rect, radius: f32) -> Shape {
        let half = rect.w.min(rect.h) * 0.5;
        let r = radius.clamp(0.01, half.max(0.01));
        // The curve starts further from the corner than an arc would. A capsule has no room for that and stays round.
        let room = ((half / r - 1.0) / 0.28).clamp(0.0, 1.0);
        Shape { rect, reach: r * (1.0 + 0.28 * room), power: 2.0 + 0.6 * room, tail: None }
    }

    pub fn with_tail(self, tail: Option<Tail>) -> Shape {
        Shape { tail, ..self }
    }

    /// With plain circular corners.
    fn round(rect: Rect, radius: f32) -> Shape {
        Shape { rect, reach: radius.clamp(0.01, (rect.w.min(rect.h) * 0.5).max(0.01)), power: 2.0, tail: None }
    }

    /// The columns from `x0` to `x1` where, up to `margin` deep, only the upper and lower edge matter.
    pub fn straight(&self, margin: f32, x0: i32, x1: i32) -> (i32, i32) {
        let side = self.reach.max(margin) + 1.0;
        let a = ((self.rect.x + side).ceil() as i32).clamp(x0, x1);
        let b = ((self.rect.right() - side).floor() as i32).clamp(x0, x1);
        if b > a { (a, b) } else { (x1, x1) }
    }

    /// Signed distance to the outline (negative inside) and the outward normal.
    #[inline]
    pub fn at(&self, x: f32, y: f32) -> (f32, f32, f32) {
        let r = &self.rect;
        let (dx, dy) = (x - r.cx(), y - r.cy());
        if let Some(t) = self.tail.filter(|t| (dy > 0.0) == (t.depth > 0.0) && (x - t.x).abs() < t.half) {
            let (out, steep) = t.at(x);
            let n = (1.0 + steep * steep).sqrt();
            return if t.depth > 0.0 { ((y - r.bottom() - out) / n, -steep / n, 1.0 / n) } else { ((r.y + out - y) / n, steep / n, -1.0 / n) };
        }
        let (sx, sy) = (if dx < 0.0 { -1.0 } else { 1.0 }, if dy < 0.0 { -1.0 } else { 1.0 });
        let (qx, qy) = (dx.abs() - r.w * 0.5 + self.reach, dy.abs() - r.h * 0.5 + self.reach);
        if qx <= 0.0 || qy <= 0.0 {
            return if qx > qy { (qx - self.reach, sx, 0.0) } else { (qy - self.reach, 0.0, sy) };
        }
        if self.power < 2.01 {
            let l = (qx * qx + qy * qy).sqrt().max(1e-4);
            return (l - self.reach, sx * qx / l, sy * qy / l);
        }
        let p = self.power;
        let (ax, ay) = (qx.powf(p - 1.0), qy.powf(p - 1.0));
        let sum = ax * qx + ay * qy;
        let l = sum.powf(1.0 / p).max(1e-4);
        // The p-norm is not a distance: dividing by the length of its gradient makes it one near the outline.
        let k = l.powf(1.0 - p);
        let (gx, gy) = (ax * k, ay * k);
        let g = (gx * gx + gy * gy).sqrt().max(1e-4);
        ((l - self.reach) / g, sx * gx / g, sy * gy / g)
    }
}

/// Owned for a window, borrowed for a set of rows being painted on a worker.
pub trait Pixels: std::ops::DerefMut<Target = [[u8; 4]]> {}
impl<T: std::ops::DerefMut<Target = [[u8; 4]]>> Pixels for T {}

pub struct Canvas<P = Vec<[u8; 4]>> {
    pub w: i32,
    pub h: i32,
    pub px: P,
}

pub type Band<'a> = Canvas<&'a mut [[u8; 4]]>;

/// All windows share a bounded set of workers. The caller draws one part itself. Nothing borrowed by
/// a task outlives this call, including pixels Windows lent to the Finder. A one-core system or a
/// failed thread allocation uses the same cuts sequentially.
pub(crate) fn draw_rows(
    px: &mut [[u8; 4]], w: i32, parts: i32, cut: impl Fn(i32) -> i32, draw: impl Fn(&mut Band<'_>, i32) + Sync,
) {
    use std::sync::LazyLock;
    static POOL: LazyLock<Option<rayon_core::ThreadPool>> = LazyLock::new(|| {
        let n = std::thread::available_parallelism().ok()?.get().min(8);
        if n < 2 { return None; }
        rayon_core::ThreadPoolBuilder::new().num_threads(n - 1).thread_name(|i| format!("Orchard paint {i}")).build().ok()
    });
    if w <= 0 || px.is_empty() {
        return;
    }
    let h = (px.len() / w as usize) as i32;
    debug_assert_eq!(px.len(), w as usize * h as usize);
    if parts <= 1 || h == 1 {
        return draw(&mut Canvas { w, h, px }, 0);
    }
    let mut rest = px;
    let mut from = 0;
    let next = |i| {
        let to = if i == parts { h } else { cut(i).clamp(from, h) };
        let (here, tail) = std::mem::take(&mut rest).split_at_mut(((to - from) * w) as usize);
        rest = tail;
        (Canvas { w, h: to - from, px: here }, std::mem::replace(&mut from, to))
    };
    let mut others = (1..=parts).map(next).filter(|(band, _)| band.h > 0);
    let Some((mut first, top)) = others.next() else { return };
    if first.h == h {
        return draw(&mut first, top);
    }
    if let Some(pool) = &*POOL {
        pool.in_place_scope(|s| {
            let draw = &draw;
            for (mut band, y) in others {
                s.spawn(move |_| draw(&mut band, y));
            }
            draw(&mut first, top);
        });
    } else {
        draw(&mut first, top);
        for (mut band, y) in others { draw(&mut band, y); }
    }
}

/// Puts a premultiplied colour (0 to 255, in BGR order) over a pixel.
#[inline]
pub fn over(d: &mut [u8; 4], b: f32, g: f32, r: f32, a: f32) {
    if a <= 0.0 && b <= 0.0 && g <= 0.0 && r <= 0.0 {
        return;
    }
    let k = 1.0 - a / 255.0;
    d[0] = (b + d[0] as f32 * k + 0.5) as u8;
    d[1] = (g + d[1] as f32 * k + 0.5) as u8;
    d[2] = (r + d[2] as f32 * k + 0.5) as u8;
    d[3] = (a + d[3] as f32 * k + 0.5) as u8;
}

/// The four parts of a pixel spread over 64 bits, so that one multiplication does all of them.
const LANES: u64 = 0x00ff_00ff_00ff_00ff;

#[inline]
fn wide(p: [u8; 4]) -> u64 {
    let v = u32::from_le_bytes(p) as u64;
    let v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
    (v | (v << 8)) & LANES
}

#[inline]
fn narrow(v: u64) -> [u8; 4] {
    let v = v & LANES;
    let v = (v | (v >> 8)) & 0x0000_ffff_0000_ffff;
    ((v | (v >> 16)) as u32).to_le_bytes()
}

/// `f` runs from 0 to 256.
#[inline]
fn lerp(a: u64, b: u64, f: u32) -> u64 {
    ((a * (256 - f as u64) + b * f as u64) >> 8) & LANES
}

/// Cover the straight part of one row. Opaque areas are a direct fill.
#[inline]
fn swath(pixels: &mut [[u8; 4]], c: Rgba, a: f32) {
    if pixels.is_empty() || a <= 0.0 {
        return;
    }
    let (b, g, r) = (c.2 * a, c.1 * a, c.0 * a);
    if a == 255.0 {
        pixels.fill([(b + 0.5) as u8, (g + 0.5) as u8, (r + 0.5) as u8, 255]);
    } else {
        for p in pixels {
            over(p, b, g, r, a);
        }
    }
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        let (w, h) = (w.max(1), h.max(1));
        Canvas { w, h, px: vec![[0; 4]; (w * h) as usize] }
    }

    /// Paint disjoint horizontal bands directly into this canvas, without temporary images.
    pub(crate) fn bands(&mut self, parts: i32, draw: impl Fn(&mut Band<'_>, i32) + Sync) {
        let parts = parts.clamp(1, self.h.max(1));
        let high = (self.h + parts - 1) / parts;
        draw_rows(&mut self.px, self.w, parts, |i| high * i, draw);
    }
}

impl<P: Pixels> Canvas<P> {
    pub fn clear(&mut self) {
        self.px.fill([0; 4]);
    }

    /// The whole pixels a rectangle touches: x0, y0, x1, y1.
    pub fn span(&self, r: Rect) -> (i32, i32, i32, i32) {
        (
            (r.x.floor() as i32).clamp(0, self.w),
            (r.y.floor() as i32).clamp(0, self.h),
            (r.right().ceil() as i32).clamp(0, self.w),
            (r.bottom().ceil() as i32).clamp(0, self.h),
        )
    }

    pub fn row(&mut self, y: i32) -> &mut [[u8; 4]] {
        let w = self.w as usize;
        let at = y as usize * w;
        &mut self.px[at..at + w]
    }

    pub fn fill(&mut self, rect: Rect, radius: f32, color: Rgba) {
        self.gradient(rect, radius, color, color);
    }

    /// A rounded rectangle whose colour runs from `top` to `bottom`.
    pub fn gradient(&mut self, rect: Rect, radius: f32, top: Rgba, bottom: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let shape = Shape::new(rect, radius);
        let (x0, y0, x1, y1) = self.span(rect.grow(1.0));
        let (s0, s1) = shape.straight(0.5, x0, x1);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let c = top.mix(bottom, ((py - rect.y) / rect.h).clamp(0.0, 1.0));
            let row = self.row(y);
            if s1 > s0 {
                let cover = (0.5 - shape.at(rect.cx(), py).0).clamp(0.0, 1.0);
                swath(&mut row[s0 as usize..s1 as usize], c, cover * c.3 * 255.0);
            }
            for x in (x0..s0).chain(s1..x1) {
                let (d, ..) = shape.at(x as f32 + 0.5, py);
                let a = (0.5 - d).clamp(0.0, 1.0) * c.3 * 255.0;
                if a > 0.0 {
                    over(&mut row[x as usize], c.2 * a, c.1 * a, c.0 * a, a);
                }
            }
        }
    }

    /// A line `width` wide along the inside of the outline.
    pub fn stroke(&mut self, rect: Rect, radius: f32, width: f32, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color.3 <= 0.0 {
            return;
        }
        let shape = Shape::new(rect, radius);
        let (x0, y0, x1, y1) = self.span(rect.grow(1.0));
        let (s0, s1) = shape.straight(width + 0.5, x0, x1);
        let alpha = |d: f32| (0.5 - d).clamp(0.0, 1.0) * (d + width + 0.5).clamp(0.0, 1.0) * color.3 * 255.0;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = self.row(y);
            if s1 > s0 {
                swath(&mut row[s0 as usize..s1 as usize], color, alpha(shape.at(rect.cx(), py).0));
            }
            for x in (x0..s0).chain(s1..x1) {
                let a = alpha(shape.at(x as f32 + 0.5, py).0);
                if a > 0.0 {
                    over(&mut row[x as usize], color.2 * a, color.1 * a, color.0 * a, a);
                }
            }
        }
    }

    /// The soft shadow a shape casts, only outside of it (glass must not be darkened by its own shadow).
    pub fn shadow(&mut self, rect: Rect, radius: f32, blur: f32, dy: f32, strength: f32) {
        self.cast_shadow(rect, radius, blur, dy, strength, |p, a| {
            if *p == [0; 4] {
                p[3] = (a + 0.5) as u8;
            } else {
                over(p, 0.0, 0.0, 0.0, a);
            }
        });
    }

    /// Only on a transparent ground where no foreground pixels have been drawn yet.
    pub(crate) fn shadow_max(&mut self, rect: Rect, radius: f32, blur: f32, dy: f32, strength: f32) {
        self.cast_shadow(rect, radius, blur, dy, strength, |p, a| p[3] = p[3].max((a + 0.5) as u8));
    }

    fn cast_shadow(&mut self, rect: Rect, radius: f32, blur: f32, dy: f32, strength: f32, put: impl Fn(&mut [u8; 4], f32)) {
        if strength <= 0.0 || blur <= 0.0 {
            return;
        }
        // Blurred this much, a plain round corner looks the same as a continuous one and is far quicker to work out.
        let (cast, own) = (Shape::round(rect.shift(0.0, dy), radius * 1.1), Shape::new(rect, radius));
        let near = Shape::round(rect, radius * 1.1);
        let reach = blur * 1.5;
        let (x0, y0, x1, y1) = self.span(rect.shift(0.0, dy).grow(reach));
        let at = |px: f32, py: f32| {
            let mut outside = near.at(px, py).0;
            if outside.abs() < radius * 0.2 + 2.0 {
                outside = own.at(px, py).0;
            }
            let outside = (outside + 0.5).clamp(0.0, 1.0);
            if outside <= 0.0 {
                return 0.0;
            }
            let t = (1.0 - (cast.at(px, py).0 + blur * 0.5) / (blur * 2.0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t) * strength * outside * 255.0
        };
        let (s0, s1) = own.straight(0.0, x0, x1);
        // Where both outlines are straight, the two sides repeat on every row.
        // This is most of the height of a vertical Dock. Keep just a few columns on the stack.
        let inset = own.reach.max(near.reach) + 1.0;
        let first = ((rect.y.max(cast.rect.y) + inset).ceil() as i32).clamp(y0, y1);
        let last = ((rect.bottom().min(cast.rect.bottom()) - inset).floor() as i32).clamp(first, y1);
        if last > first {
            let left = ((rect.x + 1.0).ceil() as i32).clamp(x0, x1);
            let right = ((rect.right() - 1.0).floor() as i32).clamp(left, x1);
            let mut strip = [0.0; 128];
            for (from, to) in [(x0, left), (right, x1)] {
                for x in (from..to).step_by(strip.len()) {
                    let end = to.min(x + strip.len() as i32);
                    let alpha = &mut strip[..(end - x) as usize];
                    for (i, a) in (x..end).zip(alpha.iter_mut()) {
                        *a = at(i as f32 + 0.5, first as f32 + 0.5);
                    }
                    for y in first..last {
                        let row = &mut self.row(y)[x as usize..end as usize];
                        for (p, &a) in row.iter_mut().zip(alpha.iter()) {
                            if a > 0.0 { put(p, a); }
                        }
                    }
                }
            }
        }
        for y in (y0..first).chain(last..y1) {
            let py = y as f32 + 0.5;
            let row = self.row(y);
            for x in (x0..s0).chain(s1..x1) {
                let a = at(x as f32 + 0.5, py);
                if a > 0.0 { put(&mut row[x as usize], a); }
            }
            let a = at(rect.cx(), py);
            if a > 0.0 && s1 > s0 {
                let pixels = &mut row[s0 as usize..s1 as usize];
                // Most shadows fall on a clear surface. One blend suffices for any uniform run.
                if pixels.len() >= 32 && pixels[1..] == pixels[..pixels.len() - 1] {
                    let mut pixel = pixels[0];
                    put(&mut pixel, a);
                    pixels.fill(pixel);
                } else {
                    pixels.iter_mut().for_each(|p| put(p, a));
                }
            }
        }
    }

    /// Draws a picture into `rect`, `shade` darkens it (0 is unchanged).
    pub fn image(&mut self, rect: Rect, picture: &Bitmap, opacity: f32, shade: f32) {
        if rect.w < 0.5 || rect.h < 0.5 || opacity <= 0.0 {
            return;
        }
        let (x0, y0, x1, y1) = self.span(rect);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let level = picture.level(rect.w.max(rect.h));
        let (lw, lh) = (level.w as f32, level.h as f32);
        let (kx, ky) = (lw / rect.w, lh / rect.h);
        let (light, solid) = (opacity * (1.0 - shade), opacity);
        // Whole pixels at their native scale need no filtering.
        if light >= 0.999 && rect.w == lw && rect.h == lh && rect.x.fract() == 0.0 && rect.y.fract() == 0.0 {
            let start = (x0 - rect.x as i32) as usize;
            for y in y0..y1 {
                let at = (y - rect.y as i32) as usize * level.w + start;
                let dst = &mut self.row(y)[x0 as usize..x1 as usize];
                let src = &level.px[at..at + dst.len()];
                for (d, &p) in dst.iter_mut().zip(src) {
                    if p[3] == 255 {
                        *d = p;
                    } else if p != [0; 4] {
                        let under = 256 - (p[3] as u64 + (p[3] >> 7) as u64);
                        *d = narrow(wide(p) + (((wide(*d) * under) >> 8) & LANES));
                    }
                }
            }
            return;
        }
        // Keep ordinary icons on the stack. Larger previews use a buffer sized to the clipped area.
        let n = (x1 - x0) as usize;
        let mut local = [(0u32, 0u32, 0u32, 0.0f32); 192];
        let mut large;
        let columns = if n <= local.len() {
            &mut local[..n]
        } else {
            large = vec![(0, 0, 0, 0.0); n];
            &mut large[..]
        };
        for (x, column) in (x0..x1).zip(columns.iter_mut()) {
            let u = ((x as f32 + 0.5 - rect.x) * kx - 0.5).clamp(0.0, lw - 1.0);
            let cover = ((x + 1) as f32).min(rect.right()) - (x as f32).max(rect.x);
            *column = (u as u32, (u as u32 + 1).min(level.w as u32 - 1), (u.fract() * 256.0) as u32, cover);
        }
        for y in y0..y1 {
            // How much of this row and column the rectangle covers, so that a moving edge glides instead of hopping.
            let cy = ((y + 1) as f32).min(rect.bottom()) - (y as f32).max(rect.y);
            let v = ((y as f32 + 0.5 - rect.y) * ky - 0.5).clamp(0.0, lh - 1.0);
            let (v0, fv) = (v as usize, (v.fract() * 256.0) as u32);
            let v1 = (v0 + 1).min(level.h - 1);
            let (ra, rb) = (&level.px[v0 * level.w..(v0 + 1) * level.w], &level.px[v1 * level.w..(v1 + 1) * level.w]);
            let row = &mut self.row(y)[x0 as usize..x1 as usize];
            for (d, &(u0, u1, fu, cx)) in row.iter_mut().zip(columns.iter()) {
                let (a, b, c, e) = (wide(ra[u0 as usize]), wide(ra[u1 as usize]), wide(rb[u0 as usize]), wide(rb[u1 as usize]));
                if a | b | c | e == 0 {
                    continue;
                }
                let s = lerp(lerp(a, b, fu), lerp(c, e, fu), fv);
                let cover = cx * cy;
                if cover >= 0.999 && light >= 0.999 {
                    let under = 256 - (((s >> 48) & 255) + ((s >> 55) & 1));
                    let old = ((wide(*d) * under) >> 8) & LANES;
                    *d = narrow(s + old);
                } else {
                    let p = narrow(s).map(|v| v as f32);
                    let k = light * cover;
                    over(d, p[0] * k, p[1] * k, p[2] * k, p[3] * solid * cover);
                }
            }
        }
    }

    /// Draws a picture turned clockwise by `angle` around its middle, `size` large.
    pub fn turned(&mut self, middle: (f32, f32), size: (f32, f32), angle: f32, picture: &Bitmap, opacity: f32, shade: f32) {
        if size.0 < 0.5 || size.1 < 0.5 || opacity <= 0.0 {
            return;
        }
        if angle.abs() < 1e-4 {
            return self.image(Rect::new(middle.0 - size.0 * 0.5, middle.1 - size.1 * 0.5, size.0, size.1), picture, opacity, shade);
        }
        let (sin, cos) = angle.sin_cos();
        let (hw, hh) = (size.0 * 0.5, size.1 * 0.5);
        let (w, h) = (hw * cos.abs() + hh * sin.abs(), hw * sin.abs() + hh * cos.abs());
        let level = picture.level(size.0.max(size.1));
        let (lw, lh) = (level.w as f32, level.h as f32);
        let (ku, kv) = (lw / size.0, lh / size.1);
        let (x0, y0, x1, y1) = self.span(Rect::new(middle.0 - w, middle.1 - h, 2.0 * w, 2.0 * h).grow(1.0));
        let light = opacity * (1.0 - shade);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - middle.1;
            // Where this row enters the picture and leaves it, for each of its two pairs of edges.
            let between = |half: f32, at: f32, slope: f32| {
                if slope.abs() < 1e-6 {
                    return if at.abs() <= half + 0.5 { (f32::MIN, f32::MAX) } else { (0.0, 0.0) };
                }
                let (a, b) = ((-half - 0.5 - at) / slope, (half + 0.5 - at) / slope);
                (a.min(b), a.max(b))
            };
            let (p, q) = (between(hw, dy * sin, cos), between(hh, dy * cos, -sin));
            let from = ((p.0.max(q.0) + middle.0 - 0.5).ceil() as i32).clamp(x0, x1);
            let to = ((p.1.min(q.1) + middle.0 - 0.5).floor() as i32 + 1).clamp(from, x1);
            let row = &mut self.row(y)[from as usize..to as usize];
            for (x, d) in (from..).zip(row) {
                let dx = x as f32 + 0.5 - middle.0;
                let (px, py) = (dx * cos + dy * sin, dy * cos - dx * sin);
                let (u, v) = (((px + hw) * ku - 0.5).clamp(0.0, lw - 1.0), ((py + hh) * kv - 0.5).clamp(0.0, lh - 1.0));
                let (u0, v0) = (u as usize, v as usize);
                let (u1, v1) = ((u0 + 1).min(level.w - 1), (v0 + 1).min(level.h - 1) * level.w);
                let v0 = v0 * level.w;
                let (a, b, c, e) = (wide(level.px[v0 + u0]), wide(level.px[v0 + u1]), wide(level.px[v1 + u0]), wide(level.px[v1 + u1]));
                if a | b | c | e == 0 {
                    continue;
                }
                let (fu, fv) = ((u.fract() * 256.0) as u32, (v.fract() * 256.0) as u32);
                let s = lerp(lerp(a, b, fu), lerp(c, e, fu), fv);
                // How much of the pixel is inside: that keeps the slanted edges smooth.
                let cover = (hw - px.abs() + 0.5).clamp(0.0, 1.0) * (hh - py.abs() + 0.5).clamp(0.0, 1.0);
                if cover >= 0.999 && light >= 0.999 {
                    let under = 256 - (((s >> 48) & 255) + ((s >> 55) & 1));
                    *d = narrow(s + (((wide(*d) * under) >> 8) & LANES));
                } else {
                    let p = narrow(s).map(|v| v as f32);
                    let k = light * cover;
                    over(d, p[0] * k, p[1] * k, p[2] * k, p[3] * opacity * cover);
                }
            }
        }
    }

    /// Fills through a mask of coverage values, `mask` being `w` pixels wide.
    pub fn mask(&mut self, left: i32, top: i32, w: usize, mask: &[u8], color: Rgba) {
        if w == 0 {
            return;
        }
        for (j, line) in mask.chunks_exact(w).enumerate() {
            let y = top + j as i32;
            if y < 0 || y >= self.h {
                continue;
            }
            let width = self.w;
            let row = self.row(y);
            for (i, &m) in line.iter().enumerate() {
                let x = left + i as i32;
                if m == 0 || x < 0 || x >= width {
                    continue;
                }
                let a = m as f32 * color.3;
                over(&mut row[x as usize], color.2 * a, color.1 * a, color.0 * a, a);
            }
        }
    }

    /// Makes fully transparent pixels of `rect` barely there: Windows then gives this window the clicks on them.
    pub fn catch_clicks(&mut self, rect: Rect) {
        let (x0, y0, x1, y1) = self.span(rect);
        for y in y0..y1 {
            for p in &mut self.row(y)[x0 as usize..x1 as usize] {
                if p[3] == 0 {
                    *p = [0, 0, 0, 1];
                }
            }
        }
    }

    /// Multiplies everything by `k`, to fade a whole window.
    pub fn fade(&mut self, k: f32) {
        let k = (k.clamp(0.0, 1.0) * 256.0) as u32;
        if k < 256 {
            for p in self.px.iter_mut() {
                *p = p.map(|v| ((v as u32 * k) >> 8) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_workers_cover_every_row_once_even_when_a_band_is_empty() {
        for h in [1, 2, 9, 41] {
            for n in [0, 1, 2, 4, 8, 24] {
                let mut whole = Canvas::new(13, h);
                let paint = |band: &mut Band<'_>, top: i32| {
                    assert!(band.h > 0);
                    for i in 0..band.h {
                        for p in band.row(i) {
                            p[0] += 1;
                            p[1] = (i + top) as u8;
                        }
                    }
                };
                whole.bands(n, paint);
                draw_rows(&mut whole.px, 13, n, |i| (i - 1) / 2, paint);
                for y in 0..h {
                    assert!(whole.row(y).iter().all(|p| *p == [2, y as u8, 0, 0]));
                }
            }
        }
        draw_rows(&mut [], 0, 3, |_| unreachable!(), |_, _| unreachable!());
    }

    #[test]
    fn shadows_over_clear_uniform_and_mixed_rows_blend_each_pixel_once() {
        for (r, radius, blur, dy) in [
            (Rect::new(5.3, 10.1, 237.8, 30.7), 8.5, 6.0, 3.2),
            (Rect::new(57.5, -12.0, 28.0, 115.0), 10.0, 18.0, -6.0),
            (Rect::new(17.25, 4.0, 0.75, 110.0), 0.0, 2.0, 0.0),
            (Rect::new(136.0, -52.5, 65.0, 244.0), 21.3, 134.0, 3.0),
            (Rect::new(12.5, 8.5, 211.0, 70.0), 6.1, 16.0, 2.0),
            (Rect::new(-8.1, 6.5, 260.5, 64.5), 14.0, 21.0, 0.0),
        ] {
            let (own, near) = (Shape::new(r, radius), Shape::round(r, radius * 1.1));
            let cast = Shape::round(r.shift(0.0, dy), radius * 1.1);
            for max in [false, true] {
                let mut c = Canvas::new(235, 87);
                for (i, p) in c.px.iter_mut().enumerate() {
                    let y = i / 235;
                    *p = match y % 4 {
                        0 => [0; 4],
                        1 => [0, 0, 0, 13],
                        2 => [23, 57, 91, 188],
                        _ => [10, 91, (i % 231) as u8, 255],
                    };
                }
                let mut reference = c.px.clone();
                let (x0, y0, x1, y1) = c.span(cast.rect.grow(blur * 1.5));
                for y in y0..y1 {
                    for x in x0..x1 {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let d = near.at(px, py).0;
                        let d = if d.abs() < radius * 0.2 + 2.0 { own.at(px, py).0 } else { d };
                        let t = (1.0 - (cast.at(px, py).0 + blur * 0.5) / (blur * 2.0)).clamp(0.0, 1.0);
                        let a = t * t * (3.0 - 2.0 * t) * 0.37 * (d + 0.5).clamp(0.0, 1.0) * 255.0;
                        let p = &mut reference[(y * c.w + x) as usize];
                        if max { p[3] = p[3].max((a + 0.5) as u8); } else { over(p, 0.0, 0.0, 0.0, a); }
                    }
                }
                if max { c.shadow_max(r, radius, blur, dy, 0.37); } else { c.shadow(r, radius, blur, dy, 0.37); }
                assert!(reference == c.px, "{r:?}, max = {max}");
            }
        }
    }

    #[test]
    fn straight_runs_match_per_pixel_blending_even_at_fractional_edges() {
        let (top, bottom) = (Rgba::hex(0xa6c1de), Rgba::hex(0xfafbe6));
        for r in [Rect::new(-8.2, 3.2, 52.75, 27.1), Rect::new(1.0, -3.0, 40.0, 24.0), Rect::new(4.5, 6.5, 2.0, 18.0)] {
            for radius in [0.0, 3.75, 15.0] {
                for width in [None, Some(1.0), Some(4.5)] {
                    for opacity in [1.0, 0.41] {
                        let top = top.alpha(opacity);
                        let mut canvas = Canvas::new(46, 30);
                        let bg = [7, 5, 10, 87];
                        canvas.px.fill(bg);
                        if let Some(size) = width {
                            canvas.stroke(r, radius, size, top);
                        } else {
                            canvas.gradient(r, radius, top, bottom.alpha(opacity));
                        }
                        let shape = Shape::new(r, radius);
                        for y in 0..canvas.h {
                            let py = y as f32 + 0.5;
                            let c = if width.is_some() { top } else { top.mix(bottom.alpha(opacity), ((py - r.y) / r.h).clamp(0.0, 1.0)) };
                            for x in 0..canvas.w {
                                let d = shape.at(x as f32 + 0.5, py).0;
                                let a = (0.5 - d).clamp(0.0, 1.0) * width.map_or(1.0, |w| (d + w + 0.5).clamp(0.0, 1.0)) * c.3 * 255.0;
                                let mut expected = bg;
                                over(&mut expected, c.2 * a, c.1 * a, c.0 * a, a);
                                assert_eq!(canvas.row(y)[x as usize], expected, "{r:?} {radius} {width:?} at {x},{y}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn an_unscaled_picture_clips_to_the_band_and_blends_transparent_pixels() {
        let p = Bitmap::new(4, 3, [[20, 40, 50, 128], [0; 4], [100, 110, 120, 255], [6, 8, 4, 10]].repeat(3));
        let bg = [40, 100, 110, 255];
        let mut c = Canvas::new(5, 5);
        c.px.fill(bg);
        c.image(Rect::new(-1.0, -1.0, 4.0, 3.0), &p, 1.0, 0.0);
        assert_eq!(c.row(0), &[bg, [100, 110, 120, 255], [44, 104, 109, 255], bg, bg]);
        assert!(c.row(2).iter().all(|p| *p == bg));
        let before = c.px.clone();
        c.image(Rect::new(1.0, -30.0, 300.0, 3.0), &p, 1.0, 0.0);
        assert_eq!(c.px, before);
    }

    #[test]
    fn the_outline_is_where_the_rectangle_ends() {
        let s = Shape::new(Rect::new(10.0, 10.0, 200.0, 80.0), 24.0);
        assert!(s.at(110.0, 10.0).0.abs() < 0.01);
        assert!(s.at(10.0, 50.0).0.abs() < 0.01);
        assert!((s.at(110.0, 20.0).0 + 10.0).abs() < 0.01);
        assert!(s.at(11.0, 11.0).0 > 0.0, "the corner is cut");
        let (_, nx, ny) = s.at(110.0, 88.0);
        assert_eq!((nx, ny), (0.0, 1.0));
    }

    #[test]
    fn a_capsule_has_round_ends() {
        let s = Shape::new(Rect::new(0.0, 0.0, 100.0, 40.0), 20.0);
        // 45 degrees around the centre of the left end, on the arc
        let k = 20.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(s.at(20.0 - k, 20.0 - k).0.abs() < 0.05);
    }

    #[test]
    fn a_picture_at_its_own_size_is_copied_exactly() {
        let px: Vec<[u8; 4]> = (0..32 * 32).map(|i| [i as u8, 255 - i as u8, 7, 255]).collect();
        let b = Bitmap::new(32, 32, px.clone());
        let mut c = Canvas::new(32, 32);
        c.image(Rect::new(0.0, 0.0, 32.0, 32.0), &b, 1.0, 0.0);
        assert_eq!(c.px, px);
        assert_eq!(narrow(wide([1, 2, 3, 4])), [1, 2, 3, 4]);
    }

    #[test]
    fn see_through_pictures_mix_with_what_is_below() {
        let b = Bitmap::new(32, 32, vec![[60, 0, 0, 128]; 32 * 32]);
        let mut c = Canvas::new(32, 32);
        c.fill(Rect::new(-9.0, -9.0, 60.0, 60.0), 0.0, Rgba::WHITE);
        c.image(Rect::new(0.0, 0.0, 32.0, 32.0), &b, 1.0, 0.0);
        let p = c.px[16 * 32 + 16];
        assert!(p[0].abs_diff(187) < 3 && p[1].abs_diff(127) < 3 && p[3] >= 253, "{p:?}");
    }

    #[test]
    fn colours_stay_premultiplied() {
        let mut c = Canvas::new(40, 40);
        c.fill(Rect::new(4.0, 4.0, 30.0, 30.0), 9.0, Rgba(1.0, 0.5, 0.2, 0.6));
        c.shadow(Rect::new(4.0, 4.0, 30.0, 30.0), 9.0, 8.0, 3.0, 0.4);
        c.stroke(Rect::new(4.0, 4.0, 30.0, 30.0), 9.0, 1.0, Rgba::WHITE.alpha(0.5));
        for p in &c.px {
            assert!(p[0] <= p[3].saturating_add(1) && p[1] <= p[3].saturating_add(1) && p[2] <= p[3].saturating_add(1), "{p:?}");
        }
    }
}
