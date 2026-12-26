//! The Dock at the sides of the display for `preview`: at rest, under the pointer, with its menus, with a folder open, an
//! icon in the hand, and in other sizes.

use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::Bitmap;
use orchard::gfx::canvas::{Canvas, Rect, Rgba};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::alert::Alert;
use orchard::ui::bar::HEIGHT;
use orchard::ui::dock::{Dock, Grip, Panes, Tile};
use orchard::ui::menu::{Item, Menu};
use orchard::ui::side::Side;
use orchard::ui::spread::Grid;
use orchard::ui::t;

use super::{SCREEN, list, save, sheet, spread, stamp};

/// The question before the bin is emptied, and the menu of a program with its last files, over a Dock below.
pub fn questions(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, tiles: &[Tile], text: &mut Text, k: f32) {
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let dark = tone == "dark";
    for (name, full, russian) in [("bin", true, true), ("bin-english", false, false)] {
        orchard::ui::set_russian(russian);
        let mut dock = Dock::new(56.0, 104.0, SCREEN);
        dock.dark = dark;
        let mut tiles = tiles.to_vec();
        if let Some(bin) = tiles.last_mut() {
            bin.icon = Some(Arc::new(orchard::ui::art::trash(full)));
        }
        let picture = tiles.last().and_then(|t| t.icon.clone());
        dock.set_tiles(tiles);
        dock.press(Some("Терминал"));
        let mut screen = Canvas { w, h, px: paper.to_vec() };
        let show = |screen: &mut Canvas, c: &Canvas, win: Rect| stamp(screen, c, (win.x * k).round() as i32, (win.y * k).round() as i32);
        let win = dock.window();
        let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        dock.paint(&mut c, text, &Panes::new(behind, dark), k);
        show(&mut screen, &c, win);
        let (title, words) = (t("Вы действительно хотите навсегда удалить объекты из Корзины?", "Are you sure you want to permanently erase the items in the Trash?"), t("Это действие нельзя отменить.", "You can’t undo this action."));
        let mut a = Alert::new(title, words, [t("Отменить", "Cancel"), t("Очистить Корзину", "Empty Trash")], picture, SCREEN, HEIGHT, dark, text);
        let win = a.window();
        a.dress(&spread::behind(paper, win, k), k);
        if !full {
            a.press((720.0 + 80.0, win.bottom() - 34.0 - 30.0));
        }
        a.step(1.0);
        let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        a.paint(&mut c, text, k);
        show(&mut screen, &c, win);
        let cards = spread::cards(5, text);
        let mut rows: Vec<Item<i32>> = cards.into_iter().map(|c| Item::new(c.thing.name, 0).picture(c.picture)).collect();
        rows.extend([Item::new("План поездки.docx — Терминал", 0).checked(true), Item::separator(), Item::dead(t("Параметры", "Options")).with(vec![Item::new("Оставить в Dock", 0)]), Item::separator()]);
        rows.extend([Item::new(t("Показать все окна", "Show All Windows"), 0), Item::new(t("Скрыть", "Hide"), 0), Item::new(t("Завершить", "Quit"), 0)]);
        let r = dock.icon("Терминал").expect("an icon");
        let mut m = Menu::new(rows, r.cx(), r.y - 24.0, true, SCREEN, text);
        m.dark = dark;
        m.point(r.cx() + 40.0, m.rect.y + 40.0);
        sheet(&mut screen, text, &m, k);
        save(&screen, &format!("{out}/{tone}-dock-{name}.png"));
    }
    orchard::ui::set_russian(true);
}

fn settle(dock: &mut Dock, at: Option<(f32, f32)>) {
    (0..120).for_each(|_| {
        dock.step(1.0 / 60.0, at);
    });
}

pub fn window_tile(tiles: &[Tile]) -> Tile {
    let mut small = Canvas::new(320, 204);
    small.fill(Rect::new(0.0, 0.0, 320.0, 204.0), 0.0, Rgba::hex(0x15181f));
    small.fill(Rect::new(0.0, 0.0, 320.0, 26.0), 0.0, Rgba::hex(0x44454a));
    for (i, colour) in [0xff605a, 0xffbc2c, 0x28c840].iter().enumerate() {
        small.fill(Rect::new(9.0 + 14.0 * i as f32, 8.0, 10.0, 10.0), 5.0, Rgba::hex(*colour));
    }
    for (i, w) in [180.0, 80.0, 130.0, 95.0, 190.0, 58.0, 16.0].iter().enumerate() {
        let color = if i % 3 == 0 { 0x77de90 } else { 0xe9ebed };
        small.fill(Rect::new(10.0, 42.0 + 18.0 * i as f32, *w, 6.0), 1.0, Rgba::hex(color));
    }
    let badge = tiles.iter().find(|t| t.key == "Терминал").and_then(|t| t.icon.as_deref());
    let icon = orchard::ui::dock::miniature(Some(&Bitmap::from_canvas(small)), badge);
    Tile { key: "миниатюра".into(), name: "Сборка — Терминал".into(), kind: orchard::ui::dock::Kind::Miniature, icon: Some(Arc::new(icon)), running: false, count: 0, grip: Grip::Fixed }
}

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, tiles: &[Tile], text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let panes = Panes::new(behind, dark);
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let mut tiles = tiles.to_vec();
    let at = tiles.len() - 1;
    tiles.insert(at, Tile { key: "Загрузки".into(), name: "Загрузки".into(), icon: Some(Arc::new(list::icon())), grip: Grip::Shelf, ..tiles[at].clone() });
    tiles[7].name = "Настройки системы и программ".into();
    let miniature = window_tile(&tiles);
    for (name, side) in [("left", Side::Left), ("right", Side::Right)] {
        let mut dock = Dock::new(56.0, 104.0, SCREEN);
        dock.dark = dark;
        dock.set_side(side, HEIGHT);
        dock.set_tiles(tiles.clone());
        let middle = |d: &Dock, key: &str| {
            let r = d.icon_at_rest(key).expect("an icon");
            (r.cx(), r.cy())
        };
        for what in ["rest", "hover", "menu", "line", "grid", "carry", "small", "window"] {
            dock.held = false;
            if what == "window" {
                let mut with = tiles.clone();
                with.insert(with.len() - 1, miniature.clone());
                dock.set_tiles(with);
            }
            dock.set_sizes(if what == "small" { 24.0 } else { 56.0 }, 104.0);
            settle(&mut dock, None);
            let on = |key: &str| Some(middle(&dock, key));
            let at = match what {
                "hover" => on("Настройки"),
                "menu" => on("Терминал"),
                "small" => on("Почта"),
                "window" => on("миниатюра"),
                _ => None,
            };
            settle(&mut dock, at);
            if what == "menu" {
                dock.held = true;
                dock.press(Some("Терминал"));
                dock.step(0.001, at);
            }
            if what == "carry" {
                let from = middle(&dock, "Музыка");
                dock.lift("Музыка", from);
                let away = if side == Side::Left { 170.0 } else { -170.0 };
                dock.carry((from.0 + away, from.1 + 30.0));
                (0..80).for_each(|_| {
                    dock.step(0.01, None);
                });
            }
            dock.set_opened((what == "grid").then_some("Загрузки"));
            let mut screen = Canvas { w, h, px: paper.to_vec() };
            let win = dock.window();
            let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            dock.paint(&mut c, text, &panes, k);
            if what == "hover" {
                // On a display of 4K at 150 %, next to the same row at the lower edge.
                let mut below = Dock::new(56.0, 104.0, SCREEN);
                below.set_tiles(tiles.clone());
                settle(&mut below, Some((720.0, 860.0)));
                for (place, d) in [("side", &dock), ("lower edge", &below)] {
                    let win = d.window();
                    let mut c = Canvas::new((win.w * 1.5).ceil() as i32, (win.h * 1.5).ceil() as i32);
                    let mut times: Vec<f64> = (0..100)
                        .map(|_| {
                            let t = Instant::now();
                            d.paint(&mut c, text, &panes, 1.5);
                            t.elapsed().as_secs_f64() * 1000.0
                        })
                        .collect();
                    times.sort_by(f64::total_cmp);
                    println!("dock at the {place} {}x{} at 150 %: {:.2} ms a frame, {:.2} at p95", c.w, c.h, times[50], times[95]);
                }
            }
            let show = |screen: &mut Canvas, c: &Canvas, win: Rect| stamp(screen, c, (win.x * k).round() as i32, (win.y * k).round() as i32);
            show(&mut screen, &c, win);
            if let Some(win) = dock.carried_window() {
                let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
                dock.paint_carried(&mut c, text, &panes.label, "Удалить", k);
                show(&mut screen, &c, win);
                dock.drop(true);
            }
            let rows = match what {
                "menu" => vec![Item::new("~ — Терминал", 0).checked(true), Item::new("Сборка", 0), Item::separator(), Item::dead("Параметры").with(vec![Item::new("Оставить в Dock", 0)]), Item::separator(), Item::new("Показать все окна", 0), Item::new("Скрыть", 0), Item::new("Завершить", 0)],
                "line" => vec![Item::new("Включить автоскрытие", 0), Item::new("Выключить увеличение", 0), Item::dead("Размещение на экране").with(vec![Item::new("Слева", 0)]), Item::dead("Убирать в Dock с эффектом").with(vec![Item::new("Джинн", 0)]), Item::separator(), Item::new("Показывать «Приложения»", 0).checked(true), Item::new("Свёрнутые окна перед Корзиной", 0), Item::new("Меню «Пуск»", 0), Item::new("Настройки Dock…", 0)],
                _ => Vec::new(),
            };
            if !rows.is_empty() {
                let r = if what == "menu" { dock.icon("Терминал") } else { dock.line() }.expect("something to belong to");
                // As `win/place.rs` puts it.
                let mut m = Menu::new(rows, 0.0, 0.0, false, SCREEN, text);
                m.rect.x = if side == Side::Left { r.right() + 24.0 } else { r.x - 24.0 - m.rect.w }.round();
                m.rect.y = (r.cy() - 27.0).round();
                m.keep_between(HEIGHT + 6.0, SCREEN.1 - 6.0);
                m.dark = dark;
                sheet(&mut screen, text, &m, k);
            }
            if what == "grid" {
                let mut g = Grid::beside("Загрузки".into(), spread::cards(7, text), middle(&dock, "Загрузки"), side, dock.leaves(), HEIGHT + 6.0, false, dark);
                let win = g.window();
                g.dress(&spread::behind(paper, win, k));
                g.step(1.0);
                let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
                g.paint(&mut c, text, (win.x, win.y), k);
                show(&mut screen, &c, win);
            }
            dock.press(None);
            save(&screen, &format!("{out}/{tone}-dock-{name}-{what}.png"));
        }
    }
}
