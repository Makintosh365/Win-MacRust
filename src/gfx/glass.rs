//! Liquid Glass: a plate that blurs what is behind it, bends it at the edge and catches light along its outline.

use super::canvas::{Canvas, Pixels, Rect, Shape, Tail, over};

pub mod melt;

/// What lies behind a window, made smaller and blurred once. Glass then only reads from it.
pub struct Backdrop {
    w: usize,
    h: usize,
    /// Pixels of the screen per texel.
    step: f32,
    px: Vec<[f32; 3]>,
    /// Average brightness, from 0 to 1.
    pub light: f32,
}

impl Backdrop {
    /// `px` is opaque BGRA, `blur` the blur radius in pixels of the picture.
    pub fn new(w: usize, h: usize, px: &[[u8; 4]], blur: f32) -> Backdrop {
        let step = ((blur / 3.0) as usize).clamp(1, 16);
        let (sw, sh) = (w.div_ceil(step).max(1), h.div_ceil(step).max(1));
        let mut small = vec![[0f32; 3]; sw * sh];
        for (j, line) in small.chunks_exact_mut(sw).enumerate() {
            for (i, o) in line.iter_mut().enumerate() {
                let (mut sum, mut n) = ([0f32; 3], 0.0);
                for y in (j * step)..((j + 1) * step).min(h) {
                    for p in &px[y * w + i * step..y * w + ((i + 1) * step).min(w)] {
                        for k in 0..3 {
                            sum[k] += p[k] as f32;
                        }
                        n += 1.0;
                    }
                }
                *o = sum.map(|v| v / f32::max(n, 1.0));
            }
        }
        // Three box blurs in a row come very close to a Gaussian one.
        let r = ((blur / step as f32) * 0.5).round() as usize;
        if r > 0 {
            let mut scratch = vec![[0.0; 3]; small.len()];
            for _ in 0..3 {
                box_blur(&small, &mut scratch, sw, sh, r);
                box_blur(&scratch, &mut small, sh, sw, r);
            }
        }
        let light = small.iter().map(|p| luma(*p)).sum::<f32>() / (small.len() as f32 * 255.0);
        Backdrop { w: sw, h: sh, step: step as f32, px: small, light }
    }

    /// For a picture that was made `by` times smaller than the screen before.
    pub fn enlarged(mut self, by: f32) -> Backdrop {
        self.step *= by;
        self
    }

    /// The blurred picture itself, as small as it is kept: its width, its height and its pixels.
    pub fn picture(&self) -> (usize, usize, Vec<[u8; 4]>) {
        (self.w, self.h, self.px.iter().map(|p| [p[0] as u8, p[1] as u8, p[2] as u8, 255]).collect())
    }

    /// One colour everywhere, given as BGR.
    pub fn flat(bgr: [u8; 3]) -> Backdrop {
        let p = bgr.map(|v| v as f32);
        Backdrop { w: 1, h: 1, step: 1.0, px: vec![p], light: luma(p) / 255.0 }
    }

    /// Average brightness of the rows from `y0` to `y1`.
    pub fn light_between(&self, y0: f32, y1: f32) -> f32 {
        let a = ((y0 / self.step) as usize).min(self.h - 1);
        let b = ((y1 / self.step).ceil() as usize).clamp(a + 1, self.h);
        let part = &self.px[a * self.w..b * self.w];
        part.iter().map(|p| luma(*p)).sum::<f32>() / (part.len() as f32 * 255.0)
    }

    /// Fills a run of pixels starting at `x`, brightened by `shine`.
    fn sample_row(&self, x: f32, y: f32, out: &mut [[u8; 4]], shine: f32, cover: f32) {
        let v = (y / self.step - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (v0, fv) = (v as usize, v.fract());
        let v1 = (v0 + 1).min(self.h - 1);
        let texel = |u: usize| -> [f32; 3] {
            let (a, b) = (self.px[v0 * self.w + u], self.px[v1 * self.w + u]);
            std::array::from_fn(|i| {
                a[i] + (b[i] - a[i]) * fv
            })
        };
        let texel = |u: usize| lit(texel(u), shine);
        // Whole numbers with 8 bits behind the point are quicker here and still finer than a shade.
        let fixed = |p: [f32; 3]| p.map(|v| (v * 256.0) as u32);
        if self.w == 1 && cover >= 1.0 {
            let [b, g, r] = fixed(texel(0)).map(|v| ((v + 128) >> 8).min(255) as u8);
            out.fill([b, g, r, 255]);
            return;
        }
        let (last, inv) = (self.w - 1, 1.0 / self.step);
        let (mut have, mut a, mut b) = (usize::MAX, [0u32; 3], [0u32; 3]);
        for (i, d) in out.iter_mut().enumerate() {
            let u = ((x + i as f32) * inv - 0.5).clamp(0.0, last as f32);
            let u0 = u as usize;
            if u0 != have {
                a = if have != usize::MAX && have + 1 == u0 { b } else { fixed(texel(u0)) };
                b = if u0 == last { a } else { fixed(texel(u0 + 1)) };
                have = u0;
            }
            let f = ((u - u0 as f32) * 256.0) as u32;
            let at = |i: usize| a[i] * (256 - f) + b[i] * f;
            if cover >= 1.0 {
                let p = |i: usize| ((at(i) + 0x8000) >> 16).min(255) as u8;
                *d = [p(0), p(1), p(2), 255];
            } else {
                let p = |i: usize| at(i) as f32 / 65536.0 * cover;
                over(d, p(0), p(1), p(2), 255.0 * cover);
            }
        }
    }

    #[inline]
    fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let u = (x / self.step - 0.5).clamp(0.0, (self.w - 1) as f32);
        let v = (y / self.step - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (u0, v0) = (u as usize, v as usize);
        let (u1, v1) = ((u0 + 1).min(self.w - 1), (v0 + 1).min(self.h - 1));
        let (fu, fv) = (u - u0 as f32, v - v0 as f32);
        let (a, b) = (self.px[v0 * self.w + u0], self.px[v0 * self.w + u1]);
        let (c, d) = (self.px[v1 * self.w + u0], self.px[v1 * self.w + u1]);
        std::array::from_fn(|i| {
            let (t, s) = (a[i] + (b[i] - a[i]) * fu, c[i] + (d[i] - c[i]) * fu);
            t + (s - t) * fv
        })
    }
}

/// A colour under the light that the edge catches. The light takes on the colour of the glass: on a Mac the outline of
/// a green tile is a pale green and not white.
#[inline]
fn lit(p: [f32; 3], shine: f32) -> [f32; 3] {
    if shine <= 0.0 {
        return p;
    }
    let strongest = p[0].max(p[1]).max(p[2]).max(70.0);
    p.map(|v| v + ((v / strongest + 1.0) * 127.5 - v) * shine)
}

#[inline]
fn luma(p: [f32; 3]) -> f32 {
    p[0] * 0.114 + p[1] * 0.587 + p[2] * 0.299
}

/// Blurs along the rows and turns the picture on its side, so that calling it twice blurs both ways.
fn box_blur(src: &[[f32; 3]], out: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let at = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
        let mut sum = [0f32; 3];
        for i in -(r as isize)..=(r as isize) {
            let p = at(i);
            for c in 0..3 {
                sum[c] += p[c];
            }
        }
        for x in 0..w {
            out[x * h + y] = sum.map(|v| v * k);
            let (add, sub) = (at((x + r + 1) as isize), at(x as isize - r as isize));
            for c in 0..3 {
                sum[c] += add[c] - sub[c];
            }
        }
    }
}

/// How a piece of glass looks. Lengths are in points.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    /// How far the edge bends the picture inwards, and how wide that edge is.
    pub bend: f32,
    pub depth: f32,
    pub saturation: f32,
    /// The brightness of the backdrop is squeezed between these two (0 to 1).
    pub range: (f32, f32),
    /// How strongly it is squeezed: 0 leaves the backdrop as it is.
    pub body: f32,
    /// Nothing gets brighter than this, so that white text stays readable; 1 is no limit.
    pub limit: f32,
    /// Strength of the light along the outline.
    pub rim: f32,
    pub shadow: f32,
    pub shadow_blur: f32,
    pub shadow_y: f32,
}

impl Glass {
    /// The plate under the Dock: clear enough to see what passes behind it. The numbers follow colours measured on both
    /// sides of the edge of a Dock (see the tests): it is a little brighter than something dark and darker than white.
    pub fn dock(dark: bool) -> Glass {
        Glass {
            bend: 22.0,
            depth: 15.0,
            saturation: if dark { 1.30 } else { 1.37 },
            range: if dark { (0.076, 0.624) } else { (0.371, 0.698) },
            body: if dark { 0.62 } else { 0.55 },
            limit: 1.0,
            rim: if dark { 0.55 } else { 0.85 },
            shadow: 0.20,
            shadow_blur: 16.0,
            shadow_y: 5.0,
        }
    }

    /// Menus and labels: thicker, text has to stay readable over anything.
    pub fn menu(dark: bool) -> Glass {
        Glass {
            bend: 18.0,
            depth: 12.0,
            saturation: 1.05,
            range: if dark { (0.12, 0.26) } else { (0.90, 1.0) },
            body: 0.93,
            limit: 1.0,
            rim: if dark { 0.42 } else { 0.9 },
            shadow: 0.26,
            shadow_blur: 20.0,
            shadow_y: 8.0,
        }
    }

    /// The tiles of Control Center, without a shadow. The numbers follow colours measured on frames of macOS 26 (see
    /// the tests): under white signs the glass keeps its brightness and gets richer in colour, under dark ones it is
    /// milk.
    pub fn tile(white_signs: bool) -> Glass {
        let shape = Glass { bend: 14.0, depth: 9.0, saturation: 1.45, range: (0.313, 0.313), body: 0.30, limit: 0.52, rim: 0.72, shadow: 0.0, shadow_blur: 0.0, shadow_y: 0.0 };
        if white_signs { shape } else { Glass { saturation: 2.95, range: (0.842, 0.936), body: 0.90, limit: 1.0, rim: 0.9, ..shape } }
    }

    /// The gallery of Control Center: thinner than a menu, the wallpaper gives it its colour. The light one follows frame
    /// 328 of the lesson by TheMacU; no frame shows a dark one.
    pub fn gallery(dark: bool) -> Glass {
        Glass {
            bend: 16.0,
            depth: 11.0,
            saturation: if dark { 1.15 } else { 1.5 },
            range: if dark { (0.105, 0.23) } else { (0.70, 0.93) },
            body: if dark { 0.82 } else { 0.75 },
            limit: 1.0,
            rim: if dark { 0.42 } else { 0.7 },
            shadow: 0.24,
            shadow_blur: 20.0,
            shadow_y: 7.0,
        }
    }
}

/// Glass in front of a certain backdrop. The colours are worked out once, on the small picture; drawing only reads them.
pub struct Pane {
    glass: Glass,
    back: Backdrop,
    /// Where the backdrop begins on the screen, in pixels.
    at: (f32, f32),
}

impl Pane {
    pub fn new(glass: Glass, behind: &Backdrop) -> Pane {
        let g = &glass;
        let px = behind
            .px
            .iter()
            .map(|p| {
                let l = luma(*p);
                let want = (g.range.0 + (g.range.1 - g.range.0) * l / 255.0) * 255.0;
                let mut light = l + (want - l) * g.body;
                let (soft, room) = (g.limit * 153.0, g.limit * 102.0);
                if g.limit < 1.0 && light > soft {
                    light = soft + room * (1.0 - (-(light - soft) / room).exp());
                }
                // Thick glass is milky: the more it evens out the brightness, the less colour comes through.
                let colour = g.saturation * (1.0 - g.body * g.body * 0.9);
                p.map(|v| (light + (v - l) * colour).clamp(0.0, 255.0))
            })
            .collect();
        Pane { glass, back: Backdrop { px, light: behind.light, ..*behind }, at: (0.0, 0.0) }
    }

    /// What the glass looks like, as something that lies behind another piece of glass on it.
    pub fn seen(&self) -> &Backdrop {
        &self.back
    }

    /// Its colour on the whole, as RGB from 0 to 1.
    pub fn colour(&self) -> [f32; 3] {
        let sum = self.back.px.iter().fold([0f32; 3], |s, p| std::array::from_fn(|i| s[i] + p[i]));
        let n = self.back.px.len().max(1) as f32 * 255.0;
        [sum[2] / n, sum[1] / n, sum[0] / n]
    }

    /// For a backdrop that is only a part of the screen.
    pub fn placed(self, x: f32, y: f32) -> Pane {
        Pane { at: (x, y), ..self }
    }
}

/// Draws a plate of glass. `origin` is where the canvas lies on the screen, `k` the pixels per point.
pub fn plate(c: &mut Canvas<impl Pixels>, rect: Rect, radius: f32, pane: &Pane, origin: (f32, f32), k: f32) {
    bubble(c, rect, radius, None, pane, origin, k);
}

/// Draws a plate that points at something with its tail, which is on the lower edge or, with a depth below zero, on the
/// upper one.
pub fn bubble(c: &mut Canvas<impl Pixels>, rect: Rect, radius: f32, tail: Option<Tail>, pane: &Pane, origin: (f32, f32), k: f32) {
    let g = &pane.glass;
    let origin = (origin.0 - pane.at.0, origin.1 - pane.at.1);
    c.shadow(rect, radius, g.shadow_blur * k, g.shadow_y * k, g.shadow);
    let shape = Shape::new(rect, radius).with_tail(tail);
    let plain = shape.with_tail(None);
    let (depth, bend) = (g.depth * k, g.bend * k);
    let line = k.max(1.0);
    // How far the edge bends the picture there, and how much light it catches.
    let edge = |d: f32, nx: f32, ny: f32| {
        // The surface curves down towards the outline: there it shows the backdrop from further inside.
        let t = (1.0 + d / depth).clamp(0.0, 1.0);
        // Light falls from the upper left; the far side gets a weaker reflection of it.
        let facing = -(nx * 0.55 + ny * 0.835);
        let ring = (1.0 + (d + 0.5) / line).clamp(0.0, 1.0);
        let glow = (1.0 + d / (depth * 0.8)).clamp(0.0, 1.0);
        let (near, far) = (facing.max(0.0), (-facing).max(0.0));
        let shine = ring * (0.22 + 0.78 * near * near + 0.5 * far * far * far) * g.rim + glow * glow * 0.10 * g.rim * facing.abs();
        (bend * t * t * t, shine.min(1.0))
    };
    let (x0, y0, x1, y1) = c.span(rect.grow(1.0));
    let (s0, s1) = shape.straight(depth, x0, x1);
    // The columns of the tail and how far it reaches: from the middle of the plate on they are worked out singly.
    let (t0, t1) = tail.map_or((s1, s1), |t| t.columns(x0, x1));
    let up = tail.is_some_and(|t| t.depth < 0.0);
    let (_, high, _, low) = tail.map_or((x0, y0, x1, y1), |t| c.span(rect.grow(t.depth.abs() + 1.0)));
    for y in if up { high..y1 } else { y0..low.max(y1) } {
        let py = y as f32 + 0.5;
        let (row, tailed) = (c.row(y), t1 > t0 && (py < rect.cy()) == up);
        let single = if tailed { t0..t1 } else { 0..0 };
        for x in (x0..s0).chain(s1..x1).filter(|x| !single.contains(x)).chain(single.clone()) {
            let px = x as f32 + 0.5;
            let (d, nx, ny) = shape.at(px, py);
            let cover = (0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                let (push, shine) = edge(d, nx, ny);
                let p = pane.back.sample(px - nx * push + origin.0, py - ny * push + origin.1);
                let [b, g, r] = lit(p, shine).map(|v| v * cover);
                over(&mut row[x as usize], b, g, r, 255.0 * cover);
            }
        }
        // Between the corners a whole row has the same edge.
        let (d, _, ny) = plain.at(rect.cx(), py);
        let cover = (0.5 - d).clamp(0.0, 1.0);
        let parts = if tailed { [(s0, t0.min(s1)), (t1.max(s0), s1)] } else { [(s0, s1), (0, 0)] };
        for (from, to) in parts.into_iter().filter(|p| p.1 > p.0 && cover > 0.0) {
            let (push, shine) = edge(d, 0.0, ny);
            pane.back.sample_row(from as f32 + 0.5 + origin.0, py - ny * push + origin.1, &mut row[from as usize..to as usize], shine, cover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurring_keeps_the_brightness_and_the_place() {
        let (w, h) = (120, 60);
        let px: Vec<[u8; 4]> = (0..w * h).map(|i| if i % w < 60 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let b = Backdrop::new(w, h, &px, 12.0);
        assert!((b.light - 0.5).abs() < 0.03, "{}", b.light);
        assert!(b.sample(4.0, 30.0)[0] < 5.0);
        assert!(b.sample(116.0, 30.0)[0] > 250.0);
        let middle = b.sample(60.0, 30.0)[0];
        assert!((100.0..155.0).contains(&middle), "{middle}");
    }

    #[test]
    fn dark_glass_is_darker_than_light_glass() {
        let back = Backdrop::flat([128, 128, 128]);
        let middle = |dark| {
            let mut c = Canvas::new(120, 80);
            plate(&mut c, Rect::new(10.0, 10.0, 100.0, 60.0), 16.0, &Pane::new(Glass::dock(dark), &back), (0.0, 0.0), 1.0);
            c.px[40 * 120 + 60]
        };
        assert!(middle(true)[0] < 110 && middle(false)[0] > 125);
        assert_eq!(middle(true)[3], 255);
    }

    #[test]
    fn the_dock_has_the_colours_of_the_mac() {
        // What lies next to the Dock and what its glass looks like there, as RGB.
        let dark = [([23, 77, 127], [23, 72, 116]), ([73, 127, 170], [55, 106, 145]), ([0, 27, 143], [13, 29, 114])]; // scene 167
        let light = [
            ([76, 87, 85], [99, 104, 114]), // scene 170, both ends
            ([77, 106, 126], [85, 119, 142]),
            ([83, 143, 126], [105, 155, 135]),  // scene 198
            ([251, 252, 252], [199, 199, 199]), // scene 182, a white window passes
        ];
        for (theme, all) in [(true, &dark[..]), (false, &light[..])] {
            for (behind, seen) in all {
                let [r, g, b]: [u8; 3] = *behind;
                let p = Pane::new(Glass::dock(theme), &Backdrop::flat([b, g, r])).back.px[0];
                let glass = [p[2], p[1], p[0]];
                for i in 0..3 {
                    assert!((glass[i] - seen[i] as f32).abs() < 22.0, "{behind:?} looks like {glass:?} and not {seen:?}");
                }
            }
        }
    }

    #[test]
    fn a_part_of_the_screen_does_as_well_as_all_of_it() {
        let (w, h) = (300usize, 200usize);
        let px: Vec<[u8; 4]> = (0..w * h).map(|i| [(i % w) as u8, (i / w) as u8, ((i % w + i / w) / 2) as u8, 255]).collect();
        let (x, y, pw, ph) = (60, 80, 200, 120);
        let part: Vec<[u8; 4]> = (0..pw * ph).map(|i| px[(y + i / pw) * w + x + i % pw]).collect();
        let draw = |pane: &Pane| {
            let mut c = Canvas::new(120, 60);
            plate(&mut c, Rect::new(5.0, 5.0, 110.0, 50.0), 16.0, pane, (100.0, 110.0), 1.0);
            c.px
        };
        let whole = draw(&Pane::new(Glass::dock(true), &Backdrop::new(w, h, &px, 6.0)));
        let piece = draw(&Pane::new(Glass::dock(true), &Backdrop::new(pw, ph, &part, 6.0)).placed(x as f32, y as f32));
        let off = whole.iter().zip(&piece).flat_map(|(a, b)| (0..4).map(|i| a[i].abs_diff(b[i]))).max().unwrap();
        assert!(off <= 2, "{off}");
    }

    #[test]
    fn the_tiles_have_the_colours_of_the_mac() {
        // What was behind the glass and what the glass looked like there, as RGB.
        let white_signs = [
            ([85, 65, 137], [92, 65, 160]),  // Control Center in 26.1
            ([27, 102, 240], [0, 96, 255]),  // and in the frames of TheMacU
            ([0, 0, 0], [24, 24, 24]),       // buttons over black, WWDC25
        ];
        let dark_signs = [([236, 237, 240], [237, 237, 240]), ([171, 189, 149], [214, 229, 197])];
        let look = |white, [r, g, b]: [u8; 3]| {
            let p = Pane::new(Glass::tile(white), &Backdrop::flat([b, g, r])).back.px[0];
            [p[2], p[1], p[0]]
        };
        for (white, all) in [(true, &white_signs[..]), (false, &dark_signs[..])] {
            for (behind, seen) in all {
                let got = look(white, *behind);
                let off = (0..3).map(|i| (got[i] - seen[i] as f32).abs()).fold(0.0, f32::max);
                assert!(off <= 8.0, "over {behind:?}: {got:?}, seen {seen:?}");
            }
        }
        // White letters need something darker behind them, also in front of a white window.
        assert!(look(true, [255, 255, 255])[1] < 135.0);
    }

    #[test]
    fn the_gallery_has_the_colour_of_the_mac() {
        // Next to it and on it in frame 328, and on one of its tiles.
        let pane = Pane::new(Glass::gallery(false), &Backdrop::flat([222, 98, 27]));
        let near = |c: [f32; 3], seen: [f32; 3]| (0..3).map(|i| (c[i] * 255.0 - seen[i]).abs()).fold(0.0, f32::max);
        assert!(near(pane.colour(), [115.0, 180.0, 243.0]) < 16.0, "{:?}", pane.colour().map(|v| v * 255.0));
        let tile = Pane::new(Glass::tile(true), pane.seen());
        assert!(near(tile.colour(), [50.0, 137.0, 214.0]) < 16.0, "{:?}", tile.colour().map(|v| v * 255.0));
        let dark = Pane::new(Glass::gallery(true), &Backdrop::flat([222, 98, 27])).colour();
        assert!(dark.iter().all(|v| *v < 0.45), "{dark:?}");
    }

    #[test]
    fn the_light_on_the_edge_has_the_colour_of_the_glass() {
        let [b, g, r] = lit([140.0, 140.0, 70.0], 0.7);
        assert!(g > r + 30.0 && (b - g).abs() < 0.1 && g < 255.0);
        assert_eq!(lit([9.0, 9.0, 9.0], 0.0), [9.0, 9.0, 9.0]);
    }

    #[test]
    fn the_corners_meet_the_straight_part_without_a_seam() {
        let px: Vec<[u8; 4]> = (0..200 * 120).map(|i| [(i % 200) as u8, (i / 200) as u8, 90, 255]).collect();
        let pane = Pane::new(Glass::dock(false), &Backdrop::new(200, 120, &px, 9.0));
        let mut c = Canvas::new(200, 120);
        plate(&mut c, Rect::new(10.0, 10.0, 180.0, 90.0), 26.0, &pane, (0.0, 0.0), 1.0);
        for y in 0..120 {
            for w in c.row(y)[42..158].windows(2) {
                assert!((0..4).all(|i| w[0][i].abs_diff(w[1][i]) <= 3), "row {y}: {w:?}");
            }
        }
    }

    #[test]
    fn a_menu_stays_pale_over_strong_colours() {
        let pane = Pane::new(Glass::menu(false), &Backdrop::flat([240, 160, 60]));
        let p = pane.back.px[0];
        assert!(p.iter().all(|v| *v > 195.0), "{p:?}");
    }
}
