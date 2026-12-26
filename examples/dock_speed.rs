//! Time a pointer moving along the Dock at 4K, 150% scaling: cargo run --profile quick --example dock_speed.
use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::{bitmap::{Bitmap, app_tile}, canvas::Canvas, glass::Backdrop, text::Text};
use orchard::ui::{dock::{Dock, Grip, Kind, Panes, Tile}, side::Side};

// Build individual icons with the actual shadows and transparent margins, outside the timed loop.
fn tile(i: usize, key: &str) -> Tile {
    let divider = key == "|";
    let icon = if divider {
        None
    } else {
        let px = (0..256 * 256).map(|p| [(p % 256) as u8, (p / 256) as u8, (i * 43) as u8, 255]).collect();
        Some(Arc::new(app_tile(&Bitmap::new(256, 256, px), false)))
    };
    Tile {
        key: key.into(), name: key.into(), kind: if divider { Kind::Separator } else { Kind::App },
        icon, running: !divider && i.is_multiple_of(3), count: 0, grip: Grip::Fixed,
    }
}

fn main() {
    let k = 1.5;
    let shot: Vec<[u8; 4]> = (0..2560 * 1440).map(|i| [(i % 2560 / 10) as u8, (i / 2560 / 6) as u8, 120, 255]).collect();
    let panes = Panes::new(&Backdrop::new(2560, 1440, &shot, 16.0).enlarged(1.5), false);
    for (side, n) in [(Side::Bottom, 14), (Side::Bottom, 40), (Side::Left, 14)] {
        let keys: Vec<String> = (0..n).map(|i| format!("Программа {i}")).chain(["|".into(), "Корзина".into()]).collect();
        let mut d = Dock::new(56.0, 104.0, (2560.0, 1440.0));
        d.set_side(side, 28.0);
        d.set_tiles(keys.iter().enumerate().map(|(i, key)| tile(i, key)).collect());
        let r = d.rest();
        let mut text = Text::new();
        let mut all: Vec<f64> = Vec::new();
        let win = d.window();
        let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        for i in 0..630 {
            let along = (i as f32 * 0.02).sin() * 0.45 + 0.5;
            let p = if side == Side::Bottom { (r.x + r.w * along, r.cy()) } else { (r.cx(), r.y + r.h * along) };
            d.step(1.0 / 144.0, Some(p));
            let t = Instant::now();
            d.paint(&mut c, &mut text, &panes, k);
            if i >= 30 {
                all.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        all.sort_by(f64::total_cmp);
        println!("{side:?}, {n} programs, {}x{}: {:.2} ms p10, {:.2} ms median, {:.2} ms p90", c.w, c.h, all[60], all[300], all[540]);
    }
}
