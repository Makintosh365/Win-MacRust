//! Pictures with smaller copies of themselves, and the tile every app icon is put on.

use super::canvas::{Canvas, Rect, Rgba, Shape};

pub struct Level {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

/// A premultiplied BGRA picture with halved copies, so that it stays clean at any smaller size.
pub struct Bitmap {
    levels: Vec<Level>,
}

impl Bitmap {
    pub fn new(w: usize, h: usize, px: Vec<[u8; 4]>) -> Bitmap {
        assert_eq!(px.len(), w * h);
        let mut levels = vec![Level { w, h, px }];
        while let Some(l) = levels.last().filter(|l| l.w > 16 && l.h > 16) {
            levels.push(halve(l));
        }
        Bitmap { levels }
    }

    /// From straight RGBA bytes, as image files hold them.
    pub fn from_rgba(w: usize, h: usize, rgba: &[u8]) -> Bitmap {
        let px = rgba
            .as_chunks::<4>()
            .0.iter()
            .map(|p| {
                let m = |v: u8| ((v as u32 * p[3] as u32 + 127) / 255) as u8;
                [m(p[2]), m(p[1]), m(p[0]), p[3]]
            })
            .collect();
        Bitmap::new(w, h, px)
    }

    pub fn from_canvas(c: Canvas) -> Bitmap {
        Bitmap::new(c.w as usize, c.h as usize, c.px)
    }

    /// Pixel storage including the smaller levels. Used to limit retained thumbnails.
    pub(crate) fn pixel_bytes(&self) -> usize {
        self.levels.iter().map(|l| std::mem::size_of_val(l.px.as_slice())).sum()
    }

    pub fn full(&self) -> &Level {
        &self.levels[0]
    }

    /// The smallest copy that still has as many pixels as asked for.
    pub fn level(&self, size: f32) -> &Level {
        self.levels.iter().rev().find(|l| l.w.max(l.h) as f32 >= size - 0.5).unwrap_or(&self.levels[0])
    }
}

fn halve(l: &Level) -> Level {
    let (w, h) = (l.w / 2, l.h / 2);
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let at = |dx: usize, dy: usize| l.px[(y * 2 + dy) * l.w + x * 2 + dx];
            let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
            px.push(std::array::from_fn(|i| ((a[i] as u32 + b[i] as u32 + c[i] as u32 + d[i] as u32 + 2) / 4) as u8));
        }
    }
    Level { w, h, px }
}

/// Side of a finished tile. The rounded square on it covers `BODY` of that, the rest is room for its shadow.
const TILE: i32 = 256;
pub const BODY: f32 = 0.86;

/// Where a picture has anything on it: x, y, width, height.
fn bounds(l: &Level) -> Option<(usize, usize, usize, usize)> {
    let whole = bounds_inside(l, 0)?;
    // For a program with only small icons Windows sets one of them, as small as it is, into a large picture with a
    // faint frame. The frame is no part of the icon.
    let rim = l.w.min(l.h) / 32;
    let on_rim = |i: usize| (i % l.w).min(l.w - 1 - i % l.w).min(i / l.w).min(l.h - 1 - i / l.w) < rim;
    let faint = || l.px.iter().enumerate().all(|(i, p)| p[3] < 128 || !on_rim(i));
    let small = bounds_inside(l, rim).filter(|b| b.2.max(b.3) * 2 <= l.w.min(l.h));
    Some(small.filter(|_| faint()).unwrap_or(whole))
}

/// The same for what is at least `rim` away from the edges.
fn bounds_inside(l: &Level, rim: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (l.w, l.h, 0, 0);
    for y in rim..l.h - rim {
        for x in rim..l.w - rim {
            if l.px[y * l.w + x][3] > 24 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > x0).then(|| (x0, y0, x1 - x0, y1 - y0))
}

/// Whether the icon is already a filled square tile, rounded or not: then it is only cut to the right outline.
fn is_tile(l: &Level, (x, y, w, h): (usize, usize, usize, usize)) -> bool {
    if (w as f32 / h as f32 - 1.0).abs() > 0.06 {
        return false;
    }
    let shape = Shape::new(Rect::new(0.0, 0.0, 1.0, 1.0).scale(w as f32), w as f32 * 0.29);
    let (mut inside, mut filled) = (0u32, 0u32);
    for j in 0..h {
        for i in 0..w {
            if shape.at(i as f32 + 0.5, j as f32 + 0.5).0 < -1.0 {
                inside += 1;
                filled += (l.px[(y + j) * l.w + x + i][3] > 200) as u32;
            }
        }
    }
    filled as f32 > inside as f32 * 0.985
}

/// How light the visible part of a picture is, from 0 to 255.
fn lightness(l: &Level) -> f32 {
    let (mut light, mut there) = (0.0f64, 0.0f64);
    for p in &l.px {
        light += p[0] as f64 * 0.114 + p[1] as f64 * 0.587 + p[2] as f64 * 0.299;
        there += p[3] as f64;
    }
    if there > 0.0 { (light / there * 255.0) as f32 } else { 128.0 }
}

/// Makes an app's icon look at home in the Dock, the way macOS treats icons of a foreign shape: a square icon is cut
/// to the rounded outline, anything else is set on a plain tile.
pub fn app_tile(icon: &Bitmap, dark: bool) -> Bitmap {
    let src = icon.full();
    let mut c = Canvas::new(TILE, TILE);
    let side = TILE as f32 * BODY;
    let body = Rect::new((TILE as f32 - side) * 0.5, (TILE as f32 - side) * 0.5 - 2.0, side, side);
    let radius = side * 0.225;
    c.shadow(body, radius, 9.0, 4.0, 0.34);
    let Some(b @ (x, y, w, h)) = bounds(src) else {
        return Bitmap::from_canvas(c);
    };
    let cut = Bitmap::new(w, h, (0..h).flat_map(|j| src.px[(y + j) * src.w + x..][..w].iter().copied()).collect());
    if is_tile(src, b) {
        let mut layer = Canvas::new(TILE, TILE);
        // A little larger than the tile, so that the icon's own rounded corners fall outside of the outline.
        layer.image(body.grow(side * 0.012), &cut, 1.0, 0.0);
        clip(&mut layer, body, radius);
        for (d, s) in c.px.iter_mut().zip(&layer.px) {
            super::canvas::over(d, s[0] as f32, s[1] as f32, s[2] as f32, s[3] as f32);
        }
    } else {
        // A white sign would vanish on the white tile and a black one on the dark tile: these get the other one.
        let own = lightness(cut.full());
        let dark = if dark { own > 45.0 } else { own > 225.0 };
        let (top, bottom) = if dark { (Rgba::hex(0x48484c), Rgba::hex(0x232326)) } else { (Rgba::hex(0xffffff), Rgba::hex(0xe6e7ec)) };
        c.gradient(body, radius, top, bottom);
        // Old programs only have small icons: those are not blown up to the size of the others.
        let k = (side * 0.70 / w.max(h) as f32).min(if w.max(h) < 40 { 2.2 } else { 4.0 });
        let (iw, ih) = (w as f32 * k, h as f32 * k);
        c.image(Rect::new(body.cx() - iw * 0.5, body.cy() - ih * 0.5, iw, ih), &cut, 1.0, 0.0);
    }
    edge_light(&mut c, body, radius);
    Bitmap::from_canvas(c)
}

/// Removes everything outside of a rounded rectangle.
pub fn clip(c: &mut Canvas, rect: Rect, radius: f32) {
    let shape = Shape::new(rect, radius);
    for y in 0..c.h {
        for (x, p) in c.row(y).iter_mut().enumerate() {
            let k = (0.5 - shape.at(x as f32 + 0.5, y as f32 + 0.5).0).clamp(0.0, 1.0);
            if k < 1.0 {
                *p = p.map(|v| (v as f32 * k + 0.5) as u8);
            }
        }
    }
}

/// The thin light along the upper left and lower right edge of a glass icon.
pub fn edge_light(c: &mut Canvas, rect: Rect, radius: f32) {
    let shape = Shape::new(rect, radius);
    let width = rect.w * 0.009;
    let (x0, y0, x1, y1) = c.span(rect.grow(1.0));
    for y in y0..y1 {
        let row = c.row(y);
        for x in x0..x1 {
            let (d, nx, ny) = shape.at(x as f32 + 0.5, y as f32 + 0.5);
            let ring = (0.5 - d).clamp(0.0, 1.0) * (1.0 + (d + 0.5) / width.max(1.0)).clamp(0.0, 1.0);
            let facing = -(nx * 0.6 + ny * 0.8);
            let a = ring * (0.10 + 0.55 * facing.abs().powi(2)) * 255.0;
            over_light(&mut row[x as usize], a);
        }
    }
}

fn over_light(p: &mut [u8; 4], a: f32) {
    // Only what is there is lit: the shadow around the tile stays a shadow.
    let a = a * p[3] as f32 / 255.0;
    super::canvas::over(p, a, a, a, a);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(f: impl Fn(f32, f32) -> bool) -> Bitmap {
        let px = (0..64 * 64).map(|i| if f((i % 64) as f32 + 0.5, (i / 64) as f32 + 0.5) { [200, 80, 20, 255] } else { [0; 4] }).collect();
        Bitmap::new(64, 64, px)
    }

    #[test]
    fn square_icons_are_cut_and_others_get_a_tile() {
        let square = icon(|x, y| (2.0..62.0).contains(&x) && (2.0..62.0).contains(&y));
        let disc = icon(|x, y| (x - 32.0).hypot(y - 32.0) < 30.0);
        let whole = |b: &Bitmap| is_tile(b.full(), bounds(b.full()).unwrap());
        assert!(whole(&square));
        assert!(!whole(&disc));
        // near the left edge, half way down: the icon itself, or the white tile
        let at = |b: Bitmap| b.full().px[128 * 256 + 30];
        assert_eq!(at(app_tile(&square, false))[0], 200);
        assert!(at(app_tile(&disc, false))[2] > 230);
    }

    #[test]
    fn a_sign_never_has_the_colour_of_its_tile() {
        let sign = |v: u8| {
            let px = (0..64 * 64).map(|i| if ((i % 64) as f32 - 32.0).hypot((i / 64) as f32 - 32.0) < 20.0 { [v, v, v, 255] } else { [0; 4] });
            Bitmap::new(64, 64, px.collect())
        };
        // the tile itself, near its left edge and half way down
        let tile = |v: u8, dark: bool| app_tile(&sign(v), dark).full().px[128 * 256 + 30][2];
        assert!(tile(255, false) < 100 && tile(255, true) < 100, "white");
        assert!(tile(0, false) > 200 && tile(0, true) > 200, "black");
        assert!(tile(128, false) > 200 && tile(128, true) < 100, "anything else follows the theme");
    }

    #[test]
    fn the_frame_around_a_small_icon_is_left_out() {
        let framed = |alpha: u8| {
            let px = (0..256 * 256).map(|i| match (i % 256, i / 256) {
                (x, y) if (105..150).contains(&x) && (106..151).contains(&y) => [200, 80, 20, 255],
                (x, y) if x.min(255 - x).min(y).min(255 - y) < 4 => [0, 0, 0, alpha],
                _ => [0; 4],
            });
            Level { w: 256, h: 256, px: px.collect() }
        };
        assert_eq!(bounds(&framed(77)), Some((105, 106, 45, 45)));
        assert_eq!(bounds(&framed(255)), Some((0, 0, 256, 256)), "a solid frame belongs to the icon");
    }

    #[test]
    fn an_empty_icon_does_not_break_anything() {
        app_tile(&icon(|_, _| false), true);
    }

    #[test]
    fn the_copy_used_is_never_smaller_than_asked() {
        let b = Bitmap::new(256, 256, vec![[9; 4]; 256 * 256]);
        assert_eq!(b.level(48.0).w, 64);
        assert_eq!(b.level(64.0).w, 64);
        assert_eq!(b.level(65.0).w, 128);
        assert_eq!(b.level(400.0).w, 256);
    }
}
