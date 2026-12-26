//! Folders and sheets of paper, drawn by Orchard itself.

use tiny_skia::{PathBuilder, Pixmap};

use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::text::{Text, Weight};
use crate::ui::art::{colour, fill, stamp};
use crate::ui::sign::Sign;

const SIDE: u32 = 256;
/// Pictures of a folder that opens, the first one closed.
pub const LEAVES: usize = 7;

/// A corner-to-corner outline: left, top, right, bottom, how much wider the upper edge is on each side, and the radius.
fn sheet(b: &mut PathBuilder, (x0, y0, x1, y1): (f32, f32, f32, f32), flare: f32, r: f32) {
    let f = flare;
    b.move_to(x0 - f + r, y0);
    b.line_to(x1 + f - r, y0);
    b.quad_to(x1 + f, y0, x1 + f * (1.0 - r / (y1 - y0)), y0 + r);
    b.line_to(x1, y1 - r);
    b.quad_to(x1, y1, x1 - r, y1);
    b.line_to(x0 + r, y1);
    b.quad_to(x0, y1, x0, y1 - r);
    b.line_to(x0 - f * (1.0 - r / (y1 - y0)), y0 + r);
    b.quad_to(x0 - f, y0, x0 - f + r, y0);
    b.close();
}

/// A blue folder. `open` runs from 0 to 1: the front leans down and gets wider, so that the paper in it shows.
pub fn folder(sign: Option<Sign>, open: f32) -> Bitmap {
    let mut c = Canvas::new(SIDE as i32, SIDE as i32);
    c.shadow(Rect::new(14.0, 40.0, 228.0, 180.0), 14.0, 7.0, 3.0, 0.20);
    let front = 71.0 + 28.0 * open;
    if let Some(mut m) = Pixmap::new(SIDE, SIDE) {
        fill(&mut m, (30.0, 90.0), colour(0x55b9e8, 1.0), colour(0x3aa0d8, 1.0), |b| {
            b.move_to(10.0, 48.0);
            b.quad_to(10.0, 32.0, 26.0, 32.0);
            b.line_to(80.0, 32.0);
            b.quad_to(90.0, 32.0, 96.0, 38.0);
            b.quad_to(104.0, 47.0, 114.0, 47.0);
            b.line_to(230.0, 47.0);
            b.quad_to(246.0, 47.0, 246.0, 63.0);
            b.line_to(246.0, 150.0);
            b.line_to(10.0, 150.0);
            b.close();
        });
        fill(&mut m, (56.0, 110.0), colour(0xffffff, 1.0), colour(0xeef3f7, 1.0), |b| sheet(b, (19.0, 58.0, 237.0, 160.0), 0.0, 6.0));
        fill(&mut m, (front - 7.0, front + 3.0), colour(0x14507a, 0.0), colour(0x14507a, 0.22), |b| sheet(b, (19.0, front - 7.0, 237.0, front + 8.0), 0.0, 2.0));
        fill(&mut m, (front, 220.0), colour(0x6cc8f7, 1.0), colour(0x3fa5de, 1.0), |b| sheet(b, (10.0, front, 246.0, 222.0), 7.0 * open, 14.0));
        // The edge of the front catches a little light.
        fill(&mut m, (front, front + 7.0), colour(0xffffff, 0.45), colour(0xffffff, 0.0), |b| sheet(b, (12.0, front, 244.0, front + 9.0), 7.0 * open, 4.0));
        stamp(&mut c, &m);
    }
    if let Some(s) = sign {
        let cy = (front + 222.0) * 0.5;
        s.draw(&mut c, 128.0, cy + 2.0, 5.2, Rgba::hex(0xbfe8ff).alpha(0.45));
        s.draw(&mut c, 128.0, cy, 5.2, Rgba::hex(0x2a86bd).alpha(0.75));
    }
    Bitmap::from_canvas(c)
}

/// A sheet of paper with the ending of the file on it, for as long as Windows has not told its own icon.
pub fn paper(ending: &str, text: &mut Text) -> Bitmap {
    let mut c = Canvas::new(SIDE as i32, SIDE as i32);
    let (x0, y0, x1, y1, fold) = (42.0, 12.0, 214.0, 240.0, 52.0);
    c.shadow(Rect::new(x0 + 2.0, y0 + 6.0, x1 - x0 - 4.0, y1 - y0 - 6.0), 12.0, 8.0, 3.0, 0.26);
    if let Some(mut m) = Pixmap::new(SIDE, SIDE) {
        fill(&mut m, (y0, y1), colour(0xffffff, 1.0), colour(0xeceef2, 1.0), |b| {
            b.move_to(x0 + 12.0, y0);
            b.line_to(x1 - fold, y0);
            b.line_to(x1, y0 + fold);
            b.line_to(x1, y1 - 12.0);
            b.quad_to(x1, y1, x1 - 12.0, y1);
            b.line_to(x0 + 12.0, y1);
            b.quad_to(x0, y1, x0, y1 - 12.0);
            b.line_to(x0, y0 + 12.0);
            b.quad_to(x0, y0, x0 + 12.0, y0);
            b.close();
        });
        fill(&mut m, (y0, y0 + fold), colour(0xd3d8e0, 1.0), colour(0xf6f7f9, 1.0), |b| {
            b.move_to(x1 - fold, y0);
            b.line_to(x1, y0 + fold);
            b.line_to(x1 - fold + 12.0, y0 + fold);
            b.quad_to(x1 - fold, y0 + fold, x1 - fold, y0 + fold - 12.0);
            b.close();
        });
        for i in 0..5 {
            let y = 96.0 + i as f32 * 17.0;
            fill(&mut m, (0.0, 1.0), colour(0xc6ccd6, 1.0), colour(0xc6ccd6, 1.0), |b| sheet(b, (66.0, y, if i == 4 { 140.0 } else { 190.0 }, y + 6.0), 0.0, 3.0));
        }
        stamp(&mut c, &m);
    }
    if !ending.is_empty() && ending.chars().count() < 6 {
        let line = text.line(&ending.to_uppercase(), 34.0, Weight::SemiBold);
        text.draw_centered(&mut c, &line, 128.0 - line.width * 0.5, 208.0, Rgba::hex(0x8a93a3));
    }
    Bitmap::from_canvas(c)
}

/// A stand-in for a disk in the path bar.
pub fn disk() -> Bitmap {
    let mut c = Canvas::new(SIDE as i32, SIDE as i32);
    let r = Rect::new(30.0, 26.0, 196.0, 200.0);
    c.shadow(r, 26.0, 8.0, 3.0, 0.24);
    c.gradient(r, 26.0, Rgba::hex(0xe6e8ec), Rgba::hex(0xaab0ba));
    c.gradient(Rect::new(30.0, 168.0, 196.0, 58.0), 26.0, Rgba::hex(0xc3c8d0), Rgba::hex(0x9299a5));
    c.fill(Rect::new(188.0, 190.0, 14.0, 14.0), 7.0, Rgba::hex(0x35c759));
    Bitmap::from_canvas(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_folder_shows_more_of_its_paper() {
        let white = |b: &Bitmap| b.full().px.iter().filter(|p| p[0] > 235 && p[2] > 230).count();
        let all: Vec<usize> = (0..LEAVES).map(|i| white(&folder(None, i as f32 / (LEAVES - 1) as f32))).collect();
        assert!(all.windows(2).all(|w| w[1] > w[0]), "{all:?}");
        // Scene 158: the edge of the front goes down by 14 pixels of a frame with two to a point, which is a ninth of
        // the icon; here that is 28 of 256.
        let edge = |open: f32| (60..160).rev().find(|y| folder(None, open).full().px[y * 256 + 128][2] > 235).unwrap() as f32;
        assert!(((edge(1.0) - edge(0.0)) / 256.0 - 14.0 / 128.0).abs() < 0.02);
    }
}
