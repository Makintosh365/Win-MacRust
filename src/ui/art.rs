//! Icons that Orchard draws itself.

use tiny_skia::*;

use crate::gfx::bitmap::{BODY, Bitmap, edge_light};
use crate::gfx::canvas::{Canvas, Rgba, over};
use crate::gfx::canvas::Rect as Area;

const SIDE: f32 = 256.0;

/// An empty tile, and where it is.
fn tile(top: u32, bottom: u32) -> (Canvas, Area, f32) {
    let mut c = Canvas::new(SIDE as i32, SIDE as i32);
    let side = SIDE * BODY;
    let body = Area::new((SIDE - side) * 0.5, (SIDE - side) * 0.5 - 2.0, side, side);
    let radius = side * 0.225;
    c.shadow(body, radius, 9.0, 4.0, 0.34);
    c.gradient(body, radius, Rgba::hex(top), Rgba::hex(bottom));
    (c, body, radius)
}

fn plain(dark: bool) -> (Canvas, Area, f32) {
    if dark { tile(0x48484c, 0x232326) } else { tile(0xffffff, 0xe6e7ec) }
}

/// Puts a drawing over a canvas of the same size.
pub(super) fn stamp(c: &mut Canvas, map: &Pixmap) {
    for (d, s) in c.px.iter_mut().zip(map.pixels()) {
        over(d, s.blue() as f32, s.green() as f32, s.red() as f32, s.alpha() as f32);
    }
}

pub(super) fn colour(rgb: u32, a: f32) -> Color {
    let c = Rgba::hex(rgb);
    Color::from_rgba(c.0, c.1, c.2, a).unwrap_or(Color::BLACK)
}

/// Fills an outline with a colour that runs from `top` to `bottom` between two heights.
pub(super) fn fill(map: &mut Pixmap, y: (f32, f32), top: Color, bottom: Color, f: impl FnOnce(&mut PathBuilder)) {
    let mut b = PathBuilder::new();
    f(&mut b);
    let stops = vec![GradientStop::new(0.0, top), GradientStop::new(1.0, bottom)];
    let shader = LinearGradient::new(Point::from_xy(0.0, y.0), Point::from_xy(0.0, y.1), stops, SpreadMode::Pad, Transform::identity());
    if let (Some(path), Some(shader)) = (b.finish(), shader) {
        map.fill_path(&path, &Paint { shader, anti_alias: true, ..Default::default() }, FillRule::Winding, Transform::identity(), None);
    }
}

fn round(b: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let (x1, y1) = (x + w, y + h);
    b.move_to(x + r, y);
    b.line_to(x1 - r, y);
    b.quad_to(x1, y, x1, y + r);
    b.line_to(x1, y1 - r);
    b.quad_to(x1, y1, x1 - r, y1);
    b.line_to(x + r, y1);
    b.quad_to(x, y1, x, y1 - r);
    b.line_to(x, y + r);
    b.quad_to(x, y, x + r, y);
    b.close();
}

/// "All apps": nine little tiles in the colours of the rainbow.
pub fn apps(dark: bool) -> Bitmap {
    let (mut c, body, radius) = plain(dark);
    let colours = [0xff453a, 0xff9f0a, 0xffd60a, 0x32d74b, 0x40c8e0, 0x0a84ff, 0x5e5ce6, 0xbf5af2, 0xff375f];
    let (cell, gap) = (body.w * 0.19, body.w * 0.065);
    let start = (body.w - 3.0 * cell - 2.0 * gap) * 0.5;
    for (i, colour) in colours.into_iter().enumerate() {
        let (col, row) = ((i % 3) as f32, (i / 3) as f32);
        let r = Area::new(body.x + start + col * (cell + gap), body.y + start + row * (cell + gap), cell, cell);
        let base = Rgba::hex(colour);
        c.gradient(r, cell * 0.28, base.mix(Rgba::WHITE, 0.18), base);
    }
    edge_light(&mut c, body, radius);
    Bitmap::from_canvas(c)
}

/// The file manager: a folder with a sheet of paper in it, on a blue tile.
pub fn files() -> Bitmap {
    let (mut c, body, radius) = tile(0x5cc6ff, 0x1277ee);
    if let Some(mut m) = Pixmap::new(SIDE as u32, SIDE as u32) {
        fill(&mut m, (70.0, 190.0), colour(0xe4f4ff, 1.0), colour(0x9fd4ff, 1.0), |b| {
            round(b, 62.0, 72.0, 62.0, 40.0, 13.0);
            round(b, 62.0, 84.0, 132.0, 96.0, 15.0);
        });
        fill(&mut m, (90.0, 150.0), colour(0xffffff, 1.0), colour(0xf0f4f8, 1.0), |b| round(b, 74.0, 92.0, 108.0, 70.0, 7.0));
        for (y, w) in [(102.0, 72.0), (113.0, 52.0)] {
            fill(&mut m, (0.0, 1.0), colour(0x9cc4e8, 1.0), colour(0x9cc4e8, 1.0), |b| round(b, 86.0, y, w, 4.5, 2.2));
        }
        // The front of the folder lies over the paper; its shadow makes that visible.
        fill(&mut m, (116.0, 128.0), colour(0x0a4c9c, 0.0), colour(0x0a4c9c, 0.28), |b| round(b, 62.0, 116.0, 132.0, 22.0, 6.0));
        fill(&mut m, (124.0, 188.0), colour(0xffffff, 1.0), colour(0xc3e5ff, 1.0), |b| round(b, 58.0, 124.0, 140.0, 62.0, 16.0));
        stamp(&mut c, &m);
    }
    edge_light(&mut c, body, radius);
    Bitmap::from_canvas(c)
}

/// A bin of frosted glass; with paper in it when it is full.
pub fn trash(full: bool) -> Bitmap {
    let mut c = Canvas::new(SIDE as i32, SIDE as i32);
    c.shadow(Area::new(78.0, 60.0, 100.0, 164.0), 22.0, 12.0, 5.0, 0.22);
    let Some(mut m) = Pixmap::new(SIDE as u32, SIDE as u32) else { return Bitmap::from_canvas(c) };
    let body = |b: &mut PathBuilder, d: f32| {
        // Its upper edge is the front of the round rim.
        b.move_to(56.0 + d, 52.0);
        b.cubic_to(60.0, 75.0, 196.0, 75.0, 200.0 - d, 52.0);
        b.line_to(184.0 - d, 214.0);
        b.quad_to(182.0 - d, 228.0 - d, 166.0, 229.0 - d);
        b.line_to(90.0, 229.0 - d);
        b.quad_to(74.0 + d, 228.0 - d, 72.0 + d, 214.0);
        b.close();
    };
    // The inside of the back wall, seen through the opening.
    fill(&mut m, (36.0, 68.0), colour(0xaab1bd, 0.95), colour(0xd5dae2, 0.95), |b| {
        if let Some(r) = Rect::from_xywh(56.0, 34.0, 144.0, 36.0) {
            b.push_oval(r);
        }
    });
    if full {
        let papers = [
            (0xffffff, 0xd9dee6, [(76.0f32, 58.0f32), (92.0, 24.0), (124.0, 14.0), (142.0, 34.0), (136.0, 70.0), (90.0, 74.0)]),
            (0xf4f7fb, 0xc9d0da, [(122.0, 62.0), (134.0, 26.0), (166.0, 20.0), (186.0, 42.0), (176.0, 72.0), (132.0, 76.0)]),
            (0xffffff, 0xe2e6ec, [(98.0, 70.0), (106.0, 40.0), (134.0, 32.0), (156.0, 50.0), (150.0, 78.0), (108.0, 80.0)]),
        ];
        for (top, bottom, points) in papers {
            fill(&mut m, (14.0, 80.0), colour(top, 1.0), colour(bottom, 1.0), |b| {
                for (i, (x, y)) in points.iter().enumerate() {
                    if i == 0 { b.move_to(*x, *y) } else { b.line_to(*x, *y) }
                }
                b.close();
            });
        }
    }
    fill(&mut m, (52.0, 228.0), colour(0xf7f9fc, 0.94), colour(0xc2c9d4, 0.94), |b| body(b, 0.0));
    // Upright grooves that come closer together towards the bottom, as on a cone.
    for i in 0..7 {
        let t = (i as f32 - 3.0) / 3.0;
        let (x0, x1) = (128.0 + t * 54.0, 128.0 + t * 44.0);
        for (dx, rgb, a) in [(0.0, 0x8d97a6, 0.36), (3.0, 0xffffff, 0.75)] {
            fill(&mut m, (80.0, 212.0), colour(rgb, a), colour(rgb, a * 0.7), |b| {
                b.move_to(x0 + dx, 84.0);
                b.line_to(x0 + dx + 3.0, 84.0);
                b.line_to(x1 + dx + 2.6, 210.0);
                b.line_to(x1 + dx, 210.0);
                b.close();
            });
        }
    }
    // The front half of the rim.
    let mut rim = PathBuilder::new();
    rim.move_to(56.0, 52.0);
    rim.cubic_to(60.0, 75.0, 196.0, 75.0, 200.0, 52.0);
    let mut back = PathBuilder::new();
    back.move_to(56.0, 52.0);
    back.cubic_to(60.0, 29.0, 196.0, 29.0, 200.0, 52.0);
    let line = |rgb, a| Paint { shader: Shader::SolidColor(colour(rgb, a)), anti_alias: true, ..Default::default() };
    let stroke = |width| Stroke { width, line_cap: LineCap::Round, ..Default::default() };
    if let (Some(front), Some(back)) = (rim.finish(), back.finish()) {
        if !full {
            m.stroke_path(&back, &line(0xffffff, 0.95), &stroke(5.0), Transform::identity(), None);
        }
        m.stroke_path(&front, &line(0x8d97a6, 0.45), &stroke(7.0), Transform::from_translate(0.0, 2.5), None);
        m.stroke_path(&front, &line(0xffffff, 1.0), &stroke(6.0), Transform::identity(), None);
    }
    stamp(&mut c, &m);
    Bitmap::from_canvas(c)
}

/// For a program that has no icon of its own.
pub fn unknown(dark: bool) -> Bitmap {
    let (mut c, body, radius) = plain(dark);
    let ink = Rgba::hex(if dark { 0x8e8e93 } else { 0xb4b8c2 });
    let window = Area::new(body.x + body.w * 0.2, body.y + body.h * 0.25, body.w * 0.6, body.h * 0.5);
    c.stroke(window, 18.0, 8.0, ink);
    c.fill(Area::new(window.x + 4.0, window.y + 24.0, window.w - 8.0, 7.0), 0.0, ink);
    edge_light(&mut c, body, radius);
    Bitmap::from_canvas(c)
}

/// The owner's M. The two upper corners meet 8 units down in a 20 × 19
/// box. Use one contour for the menu mask and the program icon.
pub(super) const MARK_ASPECT: f32 = 19.0 / 20.0;

pub(super) fn monogram(b: &mut PathBuilder, x: f32, y: f32, w: f32) {
    let bottom = y + w * MARK_ASPECT;
    b.move_to(x, y);
    b.line_to(x + w * 0.5, y + w * 0.4);
    b.line_to(x + w, y);
    b.line_to(x + w, bottom);
    b.line_to(x, bottom);
    b.close();
}

/// White mark on the graphite ground of the original logo.
pub fn logo() -> Bitmap {
    let (mut c, body, radius) = tile(0x1c1c1e, 0x1c1c1e);
    if let Some(mut map) = Pixmap::new(SIDE as u32, SIDE as u32) {
        // The solid base carries more weight than the two top corners.
        // Set the mark a little above the geometric centre of the tile.
        let width = SIDE * 0.5;
        let x = body.cx() - width * 0.5;
        let y = body.cy() - width * (MARK_ASPECT * 0.5 + 0.04);
        let mut b = PathBuilder::new();
        monogram(&mut b, x, y, width);
        if let Some(path) = b.finish() {
            let paint = Paint { shader: Shader::SolidColor(Color::WHITE), anti_alias: true, ..Default::default() };
            map.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            stamp(&mut c, &map);
        }
    }
    edge_light(&mut c, body, radius);
    Bitmap::from_canvas(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::glyph::Glyph;

    #[test]
    fn menu_mark_keeps_the_notch_and_flat_base_in_both_colours() {
        for k in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let mut light = Canvas::new(72, 72);
            let mut dark = Canvas::new(72, 72);
            Glyph::Logo.draw(&mut light, 36.0, 36.0, k, Rgba::BLACK);
            Glyph::Logo.draw(&mut dark, 36.0, 36.0, k, Rgba::WHITE);
            let (w, h) = Glyph::Logo.size();
            let (w, h) = (w * k, h * k);
            let left = (36.0 - w * 0.5).round();
            let top = (36.0 - h * 0.5).round();
            for (i, (a, b)) in light.px.iter().zip(&dark.px).enumerate() {
                let alpha = a[3];
                assert_eq!(*a, [0, 0, 0, alpha]);
                assert_eq!(*b, [alpha; 4]);
                let x = (i % 72) as f32 + 0.5 - left;
                let y = (i / 72) as f32 + 0.5 - top;
                // Ignore antialiased edge pixels. The diagonals fall 8 units for 10 across.
                let distance = x.min(w - x).min(h - y).min(y - 0.8 * x.min(w - x));
                if distance > 1.0 { assert_eq!(alpha, 255, "{k}, {x}, {y}"); }
                if distance < -1.0 { assert_eq!(alpha, 0, "{k}, {x}, {y}"); }
            }
        }
    }

    #[test]
    fn all_windows_icons_show_the_white_m_on_graphite() {
        let data = include_bytes!("../../assets/orchard.ico");
        let sizes = [256, 128, 96, 64, 48, 40, 32, 28, 24, 20, 16];
        assert_eq!(&data[..6], &[0, 0, 1, 0, sizes.len() as u8, 0]);
        for (i, side) in sizes.into_iter().enumerate() {
            let entry = 6 + i * 16;
            let number = |j| u32::from_le_bytes(data[j..j + 4].try_into().unwrap()) as usize;
            let (len, offset) = (number(entry + 8), number(entry + 12));
            let size = side as u8; // Zero denotes 256 pixels in ICONDIR.
            assert_eq!(&data[entry..entry + 2], &[size, size]);
            let frame = image::load_from_memory_with_format(&data[offset..offset + len], image::ImageFormat::Png).unwrap().to_rgba8();
            assert_eq!(frame.dimensions(), (side, side));
            let pixel = |x: f32, y: f32| frame.get_pixel((side as f32 * x) as u32, (side as f32 * y) as u32).0;
            assert!(pixel(0.0, 0.0)[3] < 16);
            for (x, y) in [(0.30, 0.36), (0.70, 0.36), (0.5, 0.56), (0.31, 0.63), (0.69, 0.63)] {
                let [r, g, b, a] = pixel(x, y);
                assert!(r.min(g).min(b) > 180 && a == 255, "{side}px {x} {y}");
            }
            for (x, y) in [(0.5, 0.29), (0.5, 0.80), (0.16, 0.5), (0.84, 0.5)] {
                let [r, g, b, a] = pixel(x, y);
                assert!(r.max(g).max(b) < 70 && a > 240, "{side}px {x} {y}");
            }
        }
    }
}
