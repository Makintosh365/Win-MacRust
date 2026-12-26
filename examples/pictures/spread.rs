//! Folders in the Dock for `preview`: the fan and the grid over them, open and on their way.

use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::Bitmap;
use orchard::gfx::canvas::{Canvas, Rect, Rgba};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::dock::{Dock, Grip, Kind, Panes, Tile};
use orchard::ui::finder::art;
use orchard::ui::spread::{Card, Fan, Grid};
use orchard::ui::stack::{Thing, pile};

use super::{SCREEN, icon, save, stamp};

/// Photographs, papers, programs and a folder.
pub fn cards(n: usize, text: &mut Text) -> Vec<Card> {
    let photo = |i: usize| {
        let mut c = Canvas::new(240, 160);
        let sky = [0x6fb1e0, 0x20304f, 0xf0a35e][i % 3];
        c.gradient(Rect::new(0.0, 0.0, 240.0, 160.0), 0.0, Rgba::hex(sky), Rgba::hex(0xdfeaf2));
        c.fill(Rect::new(-20.0, 96.0, 150.0, 90.0), 60.0, Rgba::hex(0x3f6a5b));
        c.fill(Rect::new(90.0, 110.0, 190.0, 90.0), 60.0, Rgba::hex(0x2c4a53));
        Bitmap::from_canvas(c)
    };
    let names = ["Берген, гавань.jpg", "Гейрангер-фьорд.jpg", "Бронь гостиницы.pdf", "Северное сияние, Тромсё.jpg", "План поездки.docx", "Билеты", "Таблица расходов на поездку в Норвегию.xlsx", "Музыка", "Карты.exe"];
    let of = |i: usize, text: &mut Text| {
        let (folder, picture) = match i % 9 {
            0 | 1 | 3 => (false, photo(i)),
            5 | 7 => (true, art::folder(None, 0.0)),
            8 => (false, icon(i)),
            n => (false, art::paper(["pdf", "docx", "xlsx"][n / 2 - 1], text)),
        };
        Card { thing: Thing { path: format!("{i}").into(), name: names[i % 9].into(), folder }, picture: (i != 6).then(|| Arc::new(picture)) }
    };
    (0..n).map(|i| of(i, text)).collect()
}

/// What is behind a part of the display, for glass.
pub fn behind(paper: &[[u8; 4]], win: Rect, k: f32) -> Backdrop {
    let (w, h) = ((win.w * k) as usize, (win.h * k) as usize);
    let (ox, oy) = ((win.x * k) as usize, (win.y * k) as usize);
    let wide = (SCREEN.0 * k) as usize;
    let shot: Vec<[u8; 4]> = (0..w * h).map(|i| paper.get((i / w + oy) * wide + (i % w + ox).min(wide - 1)).copied().unwrap_or([0, 0, 0, 255])).collect();
    Backdrop::new(w, h, &shot, 14.0 * k)
}

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], panes: &Panes, tiles: &[Tile], text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let mut dock = Dock::new(56.0, 104.0, SCREEN);
    dock.dark = dark;
    let all = cards(24, text);
    let first: Vec<Arc<Bitmap>> = all.iter().take(3).filter_map(|c| c.picture.clone()).collect();
    let folder = |key: &str, icon: Bitmap| Tile { key: key.into(), name: key.into(), kind: Kind::App, icon: Some(Arc::new(icon)), running: false, count: 0, grip: Grip::Shelf };
    let mut tiles = tiles.to_vec();
    let at = tiles.len() - 1;
    tiles.splice(at..at, [folder("Норвегия", pile(&first)), folder("Загрузки", pile(&first[1..]))]);
    dock.set_tiles(tiles);
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let behind = |win: Rect| behind(paper, win, k);
    for (name, n, seconds) in [("fan", 5, 1.0), ("fan-way", 5, 0.12), ("fan-many", 24, 1.0), ("grid", 7, 1.0), ("grid-way", 7, 0.08), ("grid-many", 24, 1.0)] {
        let root = dock.icon("Норвегия").unwrap();
        let root = (root.cx(), root.cy());
        let things: Vec<Card> = all.iter().take(n).cloned().collect();
        dock.set_opened(Some("Норвегия"));
        let mut screen = Canvas { w, h, px: paper.to_vec() };
        let win = dock.window();
        let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        dock.paint(&mut c, text, panes, k);
        stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
        let (win, c) = if name.starts_with("fan") {
            let mut f = Fan::new(things, root, 56.0, 34.0, dark, text);
            let win = f.window();
            let t = Instant::now();
            f.dress(text, &behind(win), k);
            let ready = t.elapsed();
            f.step(seconds);
            let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
            let t = Instant::now();
            (0..20).for_each(|_| f.paint(&mut c));
            println!("{name} {}x{}: ready in {:.1} ms, {:.2} ms a frame", c.w, c.h, ready.as_secs_f64() * 1e3, t.elapsed().as_secs_f64() * 50.0);
            (win, c)
        } else {
            let mut g = Grid::new("Норвегия".into(), things, root, dock.rest().y, 34.0, SCREEN.0, name == "grid-many", dark);
            let win = g.window();
            g.dress(&behind(win));
            g.step(seconds);
            let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
            g.paint(&mut c, text, (win.x, win.y), k);
            let t = Instant::now();
            (0..20).for_each(|_| {
                c.clear();
                g.paint(&mut c, text, (win.x, win.y), k);
            });
            println!("{name} {}x{}: {:.2} ms a frame", c.w, c.h, t.elapsed().as_secs_f64() * 50.0);
            (win, c)
        };
        stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
        save(&screen, &format!("{out}/{tone}-{name}.png"));
    }
}
