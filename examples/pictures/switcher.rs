//! The switcher of programs over a sample desktop and over a page, half dark and half light. With `FRAME` set to frame 438
//! of scene 178 also over that, where frame 462 has the one of a Mac.

use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::app_tile;
use orchard::gfx::canvas::{Canvas, Rect, Rgba};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::{Text, Weight};
use orchard::ui::switcher::{App, BLUR, Switcher};

use super::{SCREEN, icon, save, stamp};

fn apps(n: usize, dark: bool) -> Vec<App> {
    let names = ["Заметки", "Godot", "Браузер", "Finder", "Терминал", "Музыка", "Калькулятор", "Очень длинное название программы, которое шире своей иконки", "Код", "Почта"];
    (0..n).map(|i| App { id: i.to_string(), name: names[i % names.len()].into(), icon: Some(Arc::new(app_tile(&icon(i), dark))) }).collect()
}

fn put(screen: &mut Canvas, s: &Switcher, text: &mut Text, k: f32, name: &str) {
    let win = s.window();
    let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
    let (x, y) = ((win.x * k).round() as i32, (win.y * k).round() as i32);
    let shot: Vec<[u8; 4]> = (0..w * h).map(|i| screen.px[((y + i / w) * screen.w + x + i % w) as usize]).collect();
    let start = Instant::now();
    let behind = Backdrop::new(w as usize, h as usize, &shot, BLUR * k);
    let mut glass = Canvas::new(w, h);
    s.paint_glass(&mut glass, &behind, (x as f32, y as f32), k);
    let made = start.elapsed().as_secs_f64() * 1000.0;
    let mut c = Canvas::new(w, h);
    s.paint(&mut c, text, k);
    let start = Instant::now();
    for _ in 0..20 {
        c.px.copy_from_slice(&glass.px);
        s.paint(&mut c, text, k);
    }
    println!("switcher {w}x{h} {name}: {made:.1} ms once, {:.2} ms a frame", start.elapsed().as_secs_f64() * 1000.0 / 20.0);
    c.fade(s.opacity());
    stamp(screen, &c, x, y);
}

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let mut page = Canvas::new(w, h);
    for (x, ground, ink) in [(0.0, 0x19191b, Rgba::WHITE), (SCREEN.0 * 0.5, 0xffffff, Rgba::BLACK)] {
        page.fill(Rect::new(x, 0.0, SCREEN.0 * 0.5, SCREEN.1).scale(k), 0.0, Rgba::hex(ground));
        for i in 0..22 {
            let line = text.line(&format!("Строка {} страницы за переключателем программ", i + 1), 17.0 * k, Weight::Regular);
            text.draw_centered(&mut page, &line, (x + 90.0) * k, (40.0 + i as f32 * 40.0) * k, ink.alpha(0.82));
            page.fill(Rect::new(x + 40.0, 26.0 + i as f32 * 40.0, 28.0, 28.0).scale(k), 7.0 * k, [Rgba::hex(0x1e88f7), Rgba::hex(0xff9f0a), Rgba::hex(0x34c759)][i % 3]);
        }
    }
    let desktop = || Canvas { w, h, px: paper.to_vec() };
    let copy = |c: &Canvas| Canvas { w: c.w, h: c.h, px: c.px.clone() };
    for (name, n, chosen, over_page, fading) in [("few", 4, 1, false, 0.0), ("ten", 10, 7, true, 0.0), ("many", 23, 2, false, 0.0), ("going", 8, 1, true, 0.058)] {
        let mut s = Switcher::new(apps(n, dark), chosen, SCREEN).unwrap();
        s.dark = dark;
        s.step(1.0);
        if fading > 0.0 {
            s.close();
            s.step(fading);
        }
        let mut screen = if over_page { copy(&page) } else { desktop() };
        put(&mut screen, &s, text, k, name);
        // The middle of the display is all there is to see.
        let mut part = Canvas::new(w, (300.0 * k) as i32);
        stamp(&mut part, &screen, 0, -((SCREEN.1 - 300.0) * 0.5 * k) as i32);
        save(&part, &format!("{out}/{tone}-switcher-{name}.png"));
    }
    if let Some(frame) = std::env::var_os("FRAME").filter(|_| dark).and_then(|f| image::open(f).ok()) {
        let frame = frame.to_rgb8();
        let (fw, fh) = (frame.width() as i32, frame.height() as i32);
        // The recording leaves out the 70 pixels of the menu bar: the panel is in the middle of the whole display.
        let mut screen = Canvas::new(fw, fh + 70);
        for (x, y, p) in frame.enumerate_pixels() {
            screen.px[((y as i32 + 70) * fw + x as i32) as usize] = [p[2], p[1], p[0], 255];
        }
        let mut s = Switcher::new(apps(10, true), 1, (fw as f32 / 2.0, (fh + 70) as f32 / 2.0)).unwrap();
        s.step(1.0);
        put(&mut screen, &s, text, 2.0, "frame");
        let mut part = Canvas::new(fw, fh);
        stamp(&mut part, &screen, 0, -70);
        save(&part, &format!("{out}/{tone}-switcher-frame.png"));
    }
}
