//! Two displays with different scales: the bar of the one in use, the pale one of the other, and the Dock on either.

use std::sync::Arc;

use orchard::gfx::canvas::Canvas;
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::bar::{self, Bar, HEIGHT, Status};
use orchard::ui::displays::{self, Display, Side};
use orchard::ui::dock::{Dock, Panes, Tile};
use orchard::ui::net::{Net, Via};
use orchard::ui::time::Moment;

use super::{save, stamp, wallpaper};

pub fn pictures(out: &str, tone: &str, tiles: &[Tile], text: &mut Text) {
    let dark = tone == "dark";
    // As on a desk with a large display and a smaller one, whose lower edges are not in line.
    let all = [Display { id: 1, origin: (0, 0), size: (2160, 1350), k: 1.5 }, Display { id: 2, origin: (2160, 200), size: (1600, 1000), k: 1.25 }];
    for (name, used, dock_on, grounded) in [("main", 0, 0, false), ("other", 1, 1, false), ("ground", 1, 0, true)] {
        let mut desk = Canvas::new(3760, 1350);
        desk.px.fill([40, 40, 40, 255]);
        for (i, d) in all.iter().enumerate() {
            let (w, h) = d.size;
            // Every display has a wallpaper of its own.
            let paper = wallpaper(w as usize, h as usize, dark != (i == 1));
            let behind = Backdrop::new(w as usize, h as usize, &paper, 11.0 * d.k);
            stamp(&mut desk, &Canvas { w, h, px: paper }, d.origin.0, d.origin.1);
            let mut b = Bar::new(d.points().0);
            (b.light_text, b.dark, b.grounded) = (behind.light_between(0.0, HEIGHT * d.k) < 0.62, dark, grounded);
            b.paper = Some(Arc::new(bar::paper(&behind, dark, w, d.k)));
            let now = Moment { weekday: 4, day: 24, month: 12, hour: 17, minute: 5, second: 0 };
            b.status = Status { app: ["Finder", "Калькулятор"][i].into(), now, battery: None, net: Some(Net { via: Via::Cable, internet: true }), volume: Some(Some(2)) };
            b.arrange(text);
            b.settle();
            let mut c = Canvas::new(w, (HEIGHT * d.k).round() as i32);
            b.paint(&mut c, text, d.k);
            displays::fade(&mut c, if i == used { 1.0 } else { 0.0 });
            stamp(&mut desk, &c, d.origin.0, d.origin.1);
            if i == dock_on {
                let mut dock = Dock::new(56.0, 104.0, d.points());
                dock.dark = dark;
                dock.set_tiles(tiles.to_vec());
                (0..100).for_each(|_| {
                    dock.step(1.0 / 60.0, None);
                });
                let win = dock.window();
                let mut c = Canvas::new((win.w * d.k).ceil() as i32, (win.h * d.k).ceil() as i32);
                dock.paint(&mut c, text, &Panes::new(&behind, dark), d.k);
                stamp(&mut desk, &c, d.origin.0 + (win.x * d.k).round() as i32, d.origin.1 + (win.y * d.k).round() as i32);
                // The strip that is kept free for it.
                let (left, top, right, _) = Side::Bottom.strip(d, (dock.reserved() * d.k).round() as i32);
                (left..right).step_by(8).for_each(|x| desk.px[(top * desk.w + x) as usize] = [80, 80, 255, 255]);
            }
        }
        save(&desk, &format!("{out}/{tone}-displays-{name}.png"));
    }
}
