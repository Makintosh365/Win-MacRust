//! A folder in the Dock that opens as a list, for `preview`: its branches while pictures are still missing, a list that is
//! longer than the display, and the menu of the folder.

use std::sync::Arc;

use orchard::gfx::bitmap::Bitmap;
use orchard::gfx::canvas::Canvas;
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::bar::HEIGHT;
use orchard::ui::dock::{Dock, Panes};
use orchard::ui::finder::art;
use orchard::ui::menu::{Chain, DOCK_BRANCH, Item, Menu};
use orchard::ui::sign::Sign;

use super::{SCREEN, save, sheet, stamp};

/// A file by its name, a folder if that ends with a slash; `there` is how many of them have their picture.
fn rows(names: &[&str], there: usize, text: &mut Text) -> Vec<Item<usize>> {
    let row = |(i, name): (usize, &&str)| {
        let folder = name.strip_suffix('/');
        let ending = name.rsplit('.').next().unwrap_or("");
        let picture = (i < there).then(|| Arc::new(if folder.is_some() { art::folder((i == 0).then_some(Sign::Picture), 0.0) } else { art::paper(ending, text) }));
        let item = Item::new(folder.unwrap_or(name), i).picture(picture);
        if folder.is_some() { item.later() } else { item }
    };
    names.iter().enumerate().map(row).collect()
}

fn looks() -> Vec<Item<usize>> {
    let mut all = vec![Item::dead("Сортировка"), Item::new("Имя", 0), Item::new("Дата добавления", 0).checked(true), Item::new("Дата изменения", 0), Item::new("Тип", 0), Item::separator()];
    all.extend([Item::dead("Показывать как"), Item::new("Папка", 0), Item::new("Стопка", 0).checked(true), Item::separator()]);
    all.extend([Item::dead("Показывать содержимое как"), Item::new("Веер", 0), Item::new("Сетка", 0), Item::new("Список", 0).checked(true), Item::new("Автоматически", 0), Item::separator()]);
    all
}

fn keeping() -> Vec<Item<usize>> {
    vec![Item::new("Удалить из Dock", 0), Item::new("Показать в Finder", 0)]
}

fn end() -> [Item<usize>; 3] {
    [Item::separator(), Item::dead("Параметры").with(looks().into_iter().chain(keeping()).collect()), Item::new("Открыть в Finder", 0)]
}

/// Rests the pointer on a row of the last sheet for a while.
fn rest(c: &mut Chain<usize>, y: f32, seconds: f32, text: &mut Text) {
    let r = c.menus.last().expect("a sheet").rect;
    for _ in 0..(seconds * 100.0) as i32 {
        c.point((r.cx(), if y < 0.0 { r.bottom() + y } else { r.y + y }), text);
        c.menus.iter_mut().for_each(|m| {
            m.step(0.01);
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], wall: &Backdrop, dock: &mut Dock, key: &str, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    dock.held = true;
    dock.press(Some(key));
    let icon = dock.icon(key).expect("an icon");
    let open = |items: Vec<Item<usize>>, text: &mut Text| {
        let mut m = Menu::new(items, icon.cx(), icon.y - 24.0, true, SCREEN, text);
        (m.dark, m.wait) = (dark, DOCK_BRANCH);
        m.keep_between(HEIGHT + 6.0, dock.rest().y - 6.0);
        Chain::new(m, SCREEN)
    };
    let mut shots: Vec<(&str, Chain<usize>)> = Vec::new();

    let home = ["Снимки/", "Договор аренды.pdf", "Очень длинное название архива, которое ни в одно меню целиком не помещается 2026-12-25.zip", "Музыка/", "Отчёт за декабрь.docx", "Проекты/", "План.xlsx", "Установщик.exe", "видео с моря.mp4", "заметки.txt"];
    let mut c = open(rows(&home, 7, text).into_iter().chain(end()).collect(), text);
    c.menus[0].fill(|n| *n == 5, &rows(&["Orchard/", "Сайт/", "Чертежи/", "смета.xlsx", "читать.md"], 3, text));
    rest(&mut c, 6.0 + 5.5 * 22.7, 0.3, text);
    c.menus[1].fill(|n| *n == 1, &[Item::dead("Пусто")]);
    rest(&mut c, 6.0 + 1.5 * 22.7, 0.3, text);
    shots.push(("list", c));

    let many: Vec<String> = (1..90).map(|i| if i % 7 == 0 { format!("Папка {i}/") } else { format!("Снимок экрана {i}.png") }).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let mut c = open(rows(&many, 40, text).into_iter().chain(end()).collect(), text);
    c.wheel((c.menus[0].rect.cx(), 300.0), -7.3);
    rest(&mut c, 220.0, 0.6, text);
    shots.push(("list-long", c));

    let mut c = open(rows(&many, 90, text).into_iter().chain(end()).collect(), text);
    c.wheel((c.menus[0].rect.cx(), 300.0), -500.0);
    rest(&mut c, 220.0, 1.5, text);
    rest(&mut c, -(6.0 + 1.5 * 22.7), 0.3, text);
    shots.push(("list-end", c));

    let mut menu = looks();
    menu.extend([Item::dead("Параметры").with(keeping()), Item::separator(), Item::new("Открыть «Загрузки»", 0)]);
    let mut c = open(menu, text);
    rest(&mut c, -(6.0 + 24.0 + 11.0 + 12.0), 0.3, text);
    shots.push(("list-menu", c));

    let names: Vec<String> = (0..500).map(|i| format!("Документ с названием обычной длины {i} {}.docx", i * 7919 % 1000)).collect();
    let rows: Vec<Item<usize>> = names.iter().enumerate().map(|(i, n)| Item::new(n.as_str(), i).picture(None)).collect();
    let start = std::time::Instant::now();
    open(rows, text);
    println!("a list of 500 is measured in {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);

    let panes = Panes::new(wall, dark);
    for (name, c) in shots {
        let mut screen = Canvas { w: (SCREEN.0 * k) as i32, h: (SCREEN.1 * k) as i32, px: paper.to_vec() };
        let win = dock.window();
        let mut plate = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        dock.paint(&mut plate, text, &panes, k);
        stamp(&mut screen, &plate, (win.x * k) as i32, (win.y * k) as i32);
        c.menus.iter().for_each(|m| sheet(&mut screen, text, m, k));
        if name == "list-long" {
            let m = &c.menus[0];
            let (w, h) = ((m.window().w * k) as i32, (m.window().h * k) as i32);
            let (mut own, start) = (Canvas::new(w, h), std::time::Instant::now());
            let pane = m.pane(&Backdrop::new(w as usize, h as usize, &paper[..(w * h) as usize], 14.0 * k));
            let blurred = start.elapsed().as_secs_f64() * 1000.0;
            m.paint_glass(&mut own, &pane, k);
            let ready = start.elapsed().as_secs_f64() * 1000.0;
            (0..20).for_each(|_| m.paint_rows(&mut own, text, k));
            println!("list {w}x{h}: {blurred:.2} ms to blur, {:.2} for the glass, {:.2} a frame", ready - blurred, (start.elapsed().as_secs_f64() * 1000.0 - ready) / 20.0);
        }
        save(&screen, &format!("{out}/{tone}-{name}.png"));
    }
    dock.held = false;
    dock.press(None);
}

/// A folder for the Dock.
pub fn icon() -> Bitmap {
    art::folder(Some(Sign::Download), 0.0)
}
