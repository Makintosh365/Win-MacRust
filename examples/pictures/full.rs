//! Full screen for `preview`: the menu bar and the Dock over a page that fills the display, the finder that does, and the
//! menu under its green button.

use orchard::gfx::canvas::{Canvas, Rect, Rgba};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::{Text, Weight};
use orchard::ui::bar::{Bar, HEIGHT, Part};
use orchard::ui::dock::{Dock, Panes};
use orchard::ui::finder::{Tiler, View};
use orchard::ui::menu::{Item, Menu};
use orchard::ui::motion::Drawer;

use super::finder::{made, put_finder, settle};
use super::{SCREEN, save, sheet, stamp};

/// A page that fills the display: the left half in dark colours, the right one in light ones.
fn page(text: &mut Text, k: f32) -> Canvas {
    let mut c = Canvas::new((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    for (x, ground, ink, plate) in [(0.0, 0x19191b, Rgba::WHITE, 0x353538), (SCREEN.0 * 0.5, 0xffffff, Rgba::BLACK, 0xe9eaee)] {
        c.fill(Rect::new(x, 0.0, SCREEN.0 * 0.5, SCREEN.1).scale(k), 0.0, Rgba::hex(ground));
        c.fill(Rect::new(x, 0.0, SCREEN.0 * 0.5, 40.0).scale(k), 0.0, Rgba::hex(plate));
        c.fill(Rect::new(x + 90.0, 7.0, 520.0, 26.0).scale(k), 13.0 * k, Rgba::hex(ground));
        for i in 0..17 {
            let y = 80.0 + i as f32 * 48.0;
            let line = text.line(&format!("Строка {} страницы, которая заняла весь экран", i + 1), 17.0 * k, if i % 5 == 0 { Weight::Bold } else { Weight::Regular });
            text.draw_centered(&mut c, &line, (x + 90.0) * k, y * k, ink.alpha(0.82));
            c.fill(Rect::new(x + 40.0, y - 14.0, 28.0, 28.0).scale(k), 7.0 * k, [Rgba::hex(0x1e88f7), Rgba::hex(0xff9f0a), Rgba::hex(0x34c759)][i % 3]);
        }
    }
    c
}

/// The part of a screen under a rectangle, blurred for glass.
fn behind(screen: &Canvas, blur: f32) -> Backdrop {
    Backdrop::new(screen.w as usize, screen.h as usize, &screen.px, blur)
}

#[allow(clippy::too_many_arguments)]
pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], wall: &Backdrop, dock: &mut Dock, bar: &mut Bar, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let page = page(text, k);
    let copy = |c: &Canvas| Canvas { w: c.w, h: c.h, px: c.px.clone() };
    let light_text = bar.light_text;
    let mut strip = Canvas::new(w, (HEIGHT * k) as i32);
    // The bar on its way, at the times of the frames of scene 129, and then with a menu open.
    let mut way = Canvas::new(w, h / 4);
    (bar.strip, bar.dark) = (1.0, dark);
    bar.paint(&mut strip, text, k);
    for (i, t) in [0.0167, 0.05, 0.083, 0.15].into_iter().enumerate() {
        let mut d = Drawer::even(0.15, 0.15);
        d.step(true, 1.0);
        d.step(false, t);
        let part = h / 16;
        let mut one = Canvas { w, h: part, px: page.px[..(w * part) as usize].to_vec() };
        stamp(&mut one, &strip, 0, -((d.offset() * strip.h as f32).round() as i32));
        way.px[(i as i32 * part * w) as usize..((i as i32 + 1) * part * w) as usize].copy_from_slice(&one.px);
    }
    save(&way, &format!("{out}/{tone}-full-way.png"));
    let mut screen = copy(&page);
    bar.open = Some(Part::View);
    bar.paint(&mut strip, text, k);
    stamp(&mut screen, &strip, 0, 0);
    let items = vec![Item::new("Увеличить", 0).hint("Ctrl++"), Item::new("Уменьшить", 0).hint("Ctrl+-"), Item::new("Фактический размер", 0).hint("Ctrl+0"), Item::separator(), Item::new("Выйти из полноэкранного режима", 0).hint("F11")];
    let mut menu = Menu::new(items, 220.0, HEIGHT + 2.0, false, SCREEN, text);
    menu.dark = dark;
    menu.point(260.0, HEIGHT + 2.0 + 6.0 + 3.0 * 24.0 + 11.0 + 12.0);
    sheet(&mut screen, text, &menu, k);
    bar.open = None;
    // The Dock over the same page, with the glass that the eye would make for it.
    let panes = Panes::new(&behind(&page, 11.0 * k), dark);
    (0..90).for_each(|_| {
        dock.step(1.0 / 60.0, Some((640.0, 868.0)));
    });
    let win = dock.window();
    let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
    dock.paint(&mut c, text, &panes, k);
    stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
    save(&screen, &format!("{out}/{tone}-full-page.png"));
    (0..90).for_each(|_| {
        dock.step(1.0 / 60.0, None);
    });

    // The finder: all of the display with the pointer on its green button, and the same with the bar above it.
    let home = std::path::Path::new("C:\\Users\\Анна");
    let mut f = made(View::List, SCREEN, &home.join("Документы"), dark);
    settle(&mut f, text);
    f.set_full(true);
    f.set_corners(0.0);
    f.pointer_moved(71.0, 26.0);
    for (name, drop) in [("finder", 0.0), ("finder-bar", HEIGHT)] {
        let mut screen = Canvas { w, h, px: paper.to_vec() };
        put_finder(&mut screen, text, &mut f, wall, (0.0, drop), k);
        if drop > 0.0 {
            bar.go = true;
            bar.arrange(text);
            bar.paint(&mut strip, text, k);
            stamp(&mut screen, &strip, 0, 0);
            bar.go = false;
            bar.arrange(text);
        }
        save(&screen, &format!("{out}/{tone}-full-{name}.png"));
    }
    (bar.strip, bar.light_text) = (0.0, light_text);

    // The menu under the green button.
    let mut f = made(View::Columns, (900.0, 560.0), home, dark);
    settle(&mut f, text);
    f.pointer_moved(71.0, 26.0);
    let mut screen = Canvas { w, h, px: paper.to_vec() };
    let at = (200.0, 110.0);
    put_finder(&mut screen, text, &mut f, wall, at, k);
    let mut m = Tiler::new(Rect::new(at.0 + 64.5, at.1 + 19.0, 14.0, 14.0), SCREEN, dark);
    let r = m.rect;
    m.point(r.x + 35.4 + 51.5, r.y + 50.7);
    over_screen(&screen, text, &m, &format!("{out}/{tone}-full-menu.png"), k);
    let mut m = m.with_sides(SCREEN);
    m.point(r.x + 60.0, r.y + 174.8);
    m.step(true, 0.2);
    m.point(r.right() + 60.0, r.y + 174.8 + 24.0);
    over_screen(&screen, text, &m, &format!("{out}/{tone}-full-sides.png"), k);
}

/// The menu over a copy of the screen.
fn over_screen(screen: &Canvas, text: &mut Text, m: &Tiler, path: &str, k: f32) {
    let (w, mut screen) = (screen.w, Canvas { w: screen.w, h: screen.h, px: screen.px.clone() });
    let win = m.window();
    let (mw, mh, x, y) = ((win.w * k) as usize, (win.h * k) as usize, (win.x * k) as i32, (win.y * k) as i32);
    let shot: Vec<[u8; 4]> = (0..mw * mh).map(|i| screen.px[((i / mw) as i32 + y) as usize * w as usize + (i % mw) + x as usize]).collect();
    let pane = m.pane(&Backdrop::new(mw, mh, &shot, 14.0 * k));
    let mut c = Canvas::new(mw as i32, mh as i32);
    m.paint(&mut c, text, &pane, k);
    stamp(&mut screen, &c, x, y);
    save(&screen, path);
}
