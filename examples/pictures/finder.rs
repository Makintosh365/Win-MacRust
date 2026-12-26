//! The finder for `preview`: a made-up folder in all views, with its menus and Quick Look.

use std::sync::Arc;

use orchard::gfx::bitmap::Bitmap;
use orchard::gfx::canvas::{Canvas, Rect, Rgba};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::bar::HEIGHT;
use orchard::ui::finder::{self, Finder, List, Look, Mods, Mouse, Place, Prefs, Preview, Program, View, art as folders, entry::{Entry, Icon, Order, Stamp}};
use orchard::ui::menu::Menu;
use orchard::ui::sign::Sign;

use super::{SCREEN, save, sheet, stamp, wallpaper};

/// Files that are only made up, for the pictures of the finder.
fn files(folder: &std::path::Path) -> List {
    let name = folder.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let all: &[(&str, u64)] = match name.as_str() {
        "Анна" => &[("Видео", 0), ("Документы", 0), ("Загрузки", 0), ("Изображения", 0), ("Музыка", 0), ("Проекты", 0), ("Рабочий стол", 0), ("заметки.txt", 2100), ("Билеты на поезд Москва — Казань.pdf", 184_000)],
        "Документы" => &[("Договоры", 0), ("Отчёты", 0), ("Учёба", 0), ("Бюджет на 2027 год.xlsx", 48_200), ("Письмо Марии.docx", 22_400), ("План ремонта.docx", 31_000), ("Резюме.pdf", 310_000), ("список покупок.txt", 598), (".настройки", 120)],
        "Отчёты" => &[("закат.png", 2_840_000), ("Отчёт 1.docx", 40_100), ("Отчёт 2.docx", 40_900), ("Отчёт 10.docx", 43_000), ("Очень длинное название годового отчёта за 2026 год.docx", 91_000), ("данные.csv", 1_250_000), ("черновик.txt", 3100)],
        _ => &[],
    };
    let sign = |n: &str| [("Видео", Sign::Film), ("Документы", Sign::Document), ("Загрузки", Sign::Download), ("Изображения", Sign::Picture), ("Музыка", Sign::Music), ("Рабочий стол", Sign::Desktop)].iter().find(|s| s.0 == n).map(|s| s.1);
    let entry = |i: usize, (name, size): (&str, u64)| {
        let ending = name.rsplit_once('.').filter(|e| !e.0.is_empty()).map(|e| e.1);
        let is_folder = size == 0;
        let kind = match ending {
            Some("docx") => "Документ Word",
            Some("txt") => "Текстовый документ",
            Some("pdf") => "Документ PDF",
            Some("png") => "Изображение PNG",
            Some("xlsx") => "Таблица Excel",
            _ if is_folder => "Папка",
            _ => "Файл",
        };
        Entry {
            path: folder.join(name),
            name: name.into(),
            label: name.into(),
            folder: is_folder,
            hidden: name.starts_with('.'),
            size,
            created: i as u64,
            changed: 100 - i as u64,
            stamp: Stamp { year: 2026, month: 12, day: 24 - (i as u8 * 2) % 20, hour: 7 + i as u8, minute: 35 },
            kind: kind.into(),
            icon: if is_folder { Icon::Folder(sign(name)) } else if ending == Some("png") { Icon::Own(folder.join(name)) } else { Icon::Kind(ending.unwrap_or("").into()) },
        }
    };
    let all = all.iter().enumerate().map(|(i, e)| entry(i, *e)).collect();
    List::Ready(Arc::new(Order { hidden: name == "Документы", ..Order::default() }.arrange(all).into_iter().map(Arc::new).collect()))
}

fn sunset() -> Bitmap {
    let (w, h) = (900, 600);
    let mut c = Canvas { w, h, px: wallpaper(w as usize, h as usize, false) };
    c.fill(Rect::new(600.0, 90.0, 120.0, 120.0), 60.0, Rgba::hex(0xfff1c8));
    Bitmap::from_canvas(c)
}

/// Gives the finder all it asks for.
fn serve(f: &mut Finder, text: &mut Text) {
    for a in f.take_acts() {
        match a {
            finder::Act::Watch(all) => {
                if !all.is_empty() { f.set_free(Some(130_620_000_000)); }
                all.iter().for_each(|p| f.listed(p, files(p)));
            }
            finder::Act::Icons(all) => all.into_iter().for_each(|i| {
                let b = match &i {
                    Icon::Folder(s) => folders::folder(*s, 0.0),
                    Icon::Opening(s, n) => folders::folder(*s, *n as f32 / (folders::LEAVES - 1) as f32),
                    Icon::Disk => folders::disk(),
                    Icon::Kind(e) => folders::paper(e, text),
                    Icon::Own(_) => sunset(),
                };
                f.picture(i, Arc::new(b));
            }),
            finder::Act::Preview(p) => {
                let photo = p.extension().is_some_and(|e| e == "png");
                let fact = |a: &str, b: &str| (a.to_string(), b.to_string());
                let facts = vec![fact("Создан", "Вчера, 7:35"), fact("Изменён", "Сегодня, 9:12"), fact("Размеры", "900 × 600")];
                let lines = if p.extension().is_some_and(|e| e == "txt") { (1..40).map(|i| format!("{i}. Строка из файла, который ещё не закончен")).collect() } else { Vec::new() };
                f.previewed(Preview { path: p, picture: Some(Arc::new(if photo { sunset() } else { folders::paper("docx", text) })), photo, lines, facts, app: Some("Фотографии".into()) });
            }
            _ => {}
        }
    }
}

pub fn settle(f: &mut Finder, text: &mut Text) {
    for _ in 0..200 {
        serve(f, text);
        f.step(0.02);
    }
}

fn click(f: &mut Finder, x: f32, y: f32, mods: Mods, text: &mut Text) {
    let m = Mouse { x, y, clicks: 1, mods };
    f.press(m);
    f.release(m);
    serve(f, text);
}

/// The finder at a point of the screen, with its shadow unless it fills it.
pub fn put_finder(screen: &mut Canvas, text: &mut Text, f: &mut Finder, behind: &Backdrop, (x, y): (f32, f32), k: f32) {
    let ((w, h), (px, py)) = (f.size(), ((x * k) as i32, (y * k) as i32));
    let mut c = Canvas::new((w * k) as i32, (h * k) as i32);
    let pane = orchard::gfx::glass::Pane::new(finder::glass(f.dark), behind);
    for _ in 0..2 {
        let (w, h) = (c.w, c.h);
        f.refresh();
        f.paint(&mut finder::Surface::new(&mut c.px, w, h), text, &pane, (px as f32, py as f32), k);
        serve(f, text);
    }
    if f.size() == SCREEN || f.facts().full {
        return stamp(screen, &c, px, py);
    }
    let shade = finder::Shade::new(k, f.is_active());
    let mut s = Canvas::new(c.w + 2 * shade.margin, c.h + 2 * shade.margin);
    let (sw, sh) = (s.w, s.h);
    shade.paint(&mut finder::Surface::new(&mut s.px, sw, sh));
    stamp(screen, &s, px - shade.margin, py - shade.margin);
    stamp(screen, &c, px, py);
}

/// A finder over the made-up files.
pub fn made(view: View, size: (f32, f32), at: &std::path::Path, dark: bool) -> Finder {
    let home = std::path::Path::new("C:\\Users\\Анна");
    let place = |name: &str, sign, location| Place { path: if name == "Анна" { home.into() } else { home.join(name) }, label: name.into(), sign, location };
    let places = vec![
        place("Рабочий стол", Sign::Desktop, false), place("Документы", Sign::Document, false), place("Загрузки", Sign::Download, false), place("Изображения", Sign::Picture, false),
        place("Музыка", Sign::Music, false), place("Видео", Sign::Film, false), Place::computer(), place("Анна", Sign::Home, true),
        Place { path: finder::TRASH.into(), label: "Корзина".into(), sign: Sign::Trash, location: true },
    ];
    let mut f = Finder::new(at, Prefs { view, size, ..Prefs::default() });
    f.set_dark(dark);
    f.set_places(places);
    f.set_drives(Arc::from([finder::Drive::new('C', finder::DriveKind::Local, "Windows", "NTFS", finder::Space::measured(130_620_000_000, 512_000_000_000))]));
    f.today = Stamp { year: 2026, month: 12, day: 25, hour: 10, minute: 0 };
    f.dock = true;
    f
}

pub fn gallery(text: &mut Text, dark: bool) -> Finder {
    let reports = std::path::Path::new("C:\\Users\\Анна").join("Документы").join("Отчёты");
    let mut window = made(View::Gallery, (1020.0, 636.0), &reports, dark);
    window.show_files(&[reports.join("закат.png")]);
    settle(&mut window, text);
    window
}

/// Synthetic Windows volumes. No paths or labels come from the host.
pub fn computer(text: &mut Text, dark: bool) -> Finder {
    use finder::{COMPUTER, Drive, DriveKind::*, Space};
    let mut f = made(View::Columns, (1040.0, 610.0), std::path::Path::new(COMPUTER), dark);
    let room = |free: u64, total: u64| Space::measured(free << 30, total << 30);
    f.set_drives(Arc::from([
        Drive::new('C', Local, "Windows", "NTFS", room(127, 476)),
        Drive::new('D', Local, "Проекты", "NTFS", room(544, 931)),
        Drive::new('E', Local, "Архив", "NTFS", room(81, 1863)),
        Drive::new('F', Removable, "Флешка", "exFAT", room(39, 58)),
        Drive::new('G', Optical, "DVD-RW", "", Space::Empty),
        Drive::new('Z', Network, "Общий", "NTFS", room(2730, 4096)),
    ]));
    settle(&mut f, text);
    f
}

/// The finder in all its views.
pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let home = std::path::Path::new("C:\\Users\\Анна");
    let new = |view, size, at: &std::path::Path| made(view, size, at, dark);
    let shot = |name: &str, all: &mut [(Finder, (f32, f32))], text: &mut Text, more: &mut dyn FnMut(&mut Canvas, &mut Text)| {
        let mut screen = Canvas { w, h, px: paper.to_vec() };
        for (f, at) in all.iter_mut() {
            put_finder(&mut screen, text, f, behind, *at, k);
        }
        more(&mut screen, text);
        save(&screen, &format!("{out}/{tone}-finder-{name}.png"));

        // The offline viewer needs the actual full-screen layout, with square corners,
        // the status bar on the last row and no reserved space for a desktop or Dock.
        let [(window, _)] = all else { return };
        let sizes: &[(i32, i32, &str)] = match name {
            "computer" => &[(1280, 800, ""), (1040, 850, "-narrow"), (660, 1160, "-portrait"), (1820, 780, "-wide"), (2560, 720, "-ultra")],
            "options" | "gallery" | "manual" | "favorites" | "tags" => &[(1440, 900, ""), (1600, 900, "-wide")],
            _ => return,
        };
        window.set_full(true);
        window.set_corners(0.0);
        for &(width, height, suffix) in sizes {
            window.set_size(width as f32, height as f32);
            settle(window, text);
            let mut canvas = Canvas::new((width as f32 * k) as i32, (height as f32 * k) as i32);
            put_finder(&mut canvas, text, window, behind, (0.0, 0.0), k);
            assert!(canvas.px.iter().all(|p| p[3] == 255), "a gap in {name}{suffix}");
            more(&mut canvas, text);
            save(&canvas, &format!("{out}/{tone}-fullscreen-{name}{suffix}.png"));
        }
    };
    let plain = Mods::default();
    shot("computer", &mut [(computer(text, dark), (200.0, 92.0))], text, &mut |_, _| ());
    shot("gallery", &mut [(gallery(text, dark), (210.0, 82.0))], text, &mut |_, _| ());
    let mut opts = new(View::Icons, (950.0, 508.0), home);
    settle(&mut opts, text);
    opts.run(finder::Command::ViewOptions);
    shot("options", &mut [(opts, (245.0, 120.0))], text, &mut |_, _| ());
    let mut manual = new(View::Icons, (950.0, 535.0), home);
    settle(&mut manual, text);
    manual.run(finder::Command::Manual);
    for (name, x, y) in [("Проекты", 565.0, 222.0), ("Загрузки", 682.0, 272.0), ("Билеты на поезд Москва — Казань.pdf", 428.0, 337.0)] {
        manual.show_files(&[home.join(name)]);
        settle(&mut manual, text);
        let from = manual.lead_rect().unwrap();
        manual.press(Mouse { x: from.cx(), y: from.cy(), clicks: 1, mods: plain });
        manual.pointer_moved(x, y);
        manual.release(Mouse { x, y, clicks: 1, mods: plain });
        settle(&mut manual, text);
    }
    manual.set_size(798.0, 535.0);
    for _ in 0..21 { manual.step(0.02); }
    shot("manual", &mut [(manual, (321.0, 143.0))], text, &mut |_, _| ());
    let mut favorites = new(View::Icons, (950.0, 560.0), home);
    favorites.set_favorites(&[home.join("Документы").join("Отчёты"), home.join("Изображения").join("Путешествия")]);
    favorites.prefs.grid.background = 1;
    favorites.run(finder::Command::TabBar);
    settle(&mut favorites, text);
    shot("favorites", &mut [(favorites, (245.0, 120.0))], text, &mut |_, _| ());
    let mut columns = new(View::Columns, (1060.0, 620.0), home);
    settle(&mut columns, text);
    for (x, y) in [(230.0, 112.5), (450.0, 134.5), (670.0, 90.5)] {
        click(&mut columns, x, y, plain, text);
        settle(&mut columns, text);
    }
    shot("columns", &mut [(columns, (190.0, 90.0))], text, &mut |_, _| ());
    // Three tabs with the pointer on one that is not on view, and two with files under the strip.
    let mut three = new(View::Columns, (900.0, 420.0), home);
    settle(&mut three, text);
    three.new_tab(&home.join("Документы").join("Отчёты"), true);
    three.new_tab(&home.join("Загрузки"), true);
    settle(&mut three, text);
    click(&mut three, 250.0, 168.0, plain, text);
    three.pointer_moved(520.0, 66.0);
    settle(&mut three, text);
    let mut two = new(View::List, (780.0, 420.0), &home.join("Документы"));
    settle(&mut two, text);
    two.new_tab(home, true);
    settle(&mut two, text);
    let facts = three.facts();
    shot("tabs", &mut [(two, (600.0, 60.0)), (three, (60.0, 400.0))], text, &mut |screen, text| {
        let mut menu = Menu::new(finder::menus::of_tab(&facts, 1), 640.0, 480.0, false, SCREEN, text);
        menu.dark = dark;
        sheet(screen, text, &menu, k);
    });
    // A path that is being typed, and the programs for a file.
    let mut typed = new(View::List, (780.0, 420.0), &home.join("Документы"));
    settle(&mut typed, text);
    typed.run(finder::Command::GoTo);
    typed.paste_text("%APPDATA%\\Orchard");
    settle(&mut typed, text);
    let mut with = new(View::Columns, (820.0, 420.0), &home.join("Документы"));
    settle(&mut with, text);
    click(&mut with, 260.0, 156.0, plain, text);
    settle(&mut with, text);
    let program = |id: &str, name: &str, icon| Program { id: id.into(), name: name.into(), icon: Some(Arc::new(icon)) };
    let own = with.chosen()[0].path.extension().unwrap().to_string_lossy().into_owned();
    with.set_programs(own, vec![program("a", "Word", folders::paper("docx", text)), program("b", "WordPad", sunset()), program("c", "LibreOffice Writer", folders::disk())]);
    let facts = with.facts();
    shot("open-with", &mut [(typed, (640.0, 14.0)), (with, (40.0, 444.0))], text, &mut |screen, text| {
        let mut menu = Menu::new(finder::menus::of_file(&facts), 330.0, 590.0, false, SCREEN, text);
        menu.dark = dark;
        menu.keep_above(SCREEN.1);
        menu.point(menu.rect.x + 40.0, menu.rect.y + 6.0 + 24.0 + 12.0);
        menu.step(0.2);
        if let Some(m) = menu.wants_branch().and_then(|i| menu.beside(i, SCREEN, text)) {
            menu.set_branch(menu.wants_branch());
            sheet(screen, text, &menu, k);
            sheet(screen, text, &m, k);
        }
    });
    let mut back = new(View::Icons, (760.0, 470.0), &home.join("Документы"));
    settle(&mut back, text);
    click(&mut back, 220.0, 96.0, plain, text);
    back.set_active(false);
    let mut icons = new(View::Icons, (849.0, 435.0), home);
    settle(&mut icons, text);
    click(&mut icons, 358.0, 98.0, plain, text);
    icons.pointer_moved(50.0, 26.0);
    shot("icons", &mut [(back, (80.0, 60.0)), (icons, (420.0, 330.0))], text, &mut |screen, text| {
        let p = Preview { picture: Some(Arc::new(sunset())), photo: true, app: Some("Фотографии".into()), ..Preview::default() };
        let mut look = Look::new(p, "закат.png".into(), String::new(), Rect::default(), (700.0, 640.0), text);
        look.dark = dark;
        while look.step(0.05) {}
        let win = look.window();
        let (lw, lh) = ((win.w * k) as usize, (win.h * k) as usize);
        let (x, y) = ((980.0 * k) as i32, (40.0 * k) as i32);
        let shot: Vec<[u8; 4]> = (0..lw * lh).map(|i| screen.px[(((i / lw) as i32 + y).min(h - 1) * w + ((i % lw) as i32 + x).min(w - 1)) as usize]).collect();
        let mut c = Canvas::new(lw as i32, lh as i32);
        let pane = look.pane(&Backdrop::new(lw, lh, &shot, 14.0 * k));
        look.paint(&mut c, text, &pane, k);
        stamp(screen, &c, x, y);
    });
    let folder = home.join("Документы");
    let mut tagged = new(View::List, (1020.0, 520.0), &folder);
    let mut colours = finder::Tags::default();
    if let List::Ready(rows) = files(&folder) {
        for (row, tag) in rows.iter().filter(|e| !e.hidden).zip(finder::Tag::ALL) {
            colours.toggle(std::slice::from_ref(row), Some(tag));
        }
    }
    tagged.set_tags(Arc::new(colours));
    settle(&mut tagged, text);
    tagged.show_files(&[folder.join("Отчёты")]);
    settle(&mut tagged, text);
    let items = finder::menus::of_file(&tagged.facts());
    shot("tags", &mut [(tagged, (160.0, 104.0))], text, &mut |screen, text| {
        let mut menu = Menu::new(items.clone(), 736.0, 226.0, false, SCREEN, text);
        menu.dark = dark;
        let i = menu.items.iter().position(|r| r.more.iter().any(|m| matches!(m.command, Some(finder::Command::Tag(_))))).unwrap();
        menu.walk(false);
        menu.set_branch(Some(i));
        menu.yield_to_branch();
        let mut sub = menu.beside(i, SCREEN, text).unwrap();
        sub.point(sub.rect.x + 40.0, sub.rect.y + 90.0);
        sheet(screen, text, &menu, k);
        sheet(screen, text, &sub, k);
    });
    let mut list = new(View::List, (961.0, 600.0), &home.join("Документы"));
    list.prefs.order.hidden = true;
    settle(&mut list, text);
    click(&mut list, 199.0, 155.5, plain, text);
    settle(&mut list, text);
    click(&mut list, 300.0, 175.0, plain, text);
    click(&mut list, 300.0, 215.0, Mods { shift: true, ..plain }, text);
    let facts = list.facts();
    shot("list", &mut [(list, (140.0, 90.0))], text, &mut |screen, text| {
        let mut menu = Menu::new(finder::menus::of_folder(&facts), 560.0, 470.0, false, SCREEN, text);
        menu.dark = dark;
        let row = (650.0, 470.0 + 6.0 + 3.0 * 24.0 + 2.0 * 11.0 + 12.0);
        menu.point(row.0, row.1);
        menu.step(0.2);
        if let Some(mut m) = menu.wants_branch().and_then(|i| menu.beside(i, SCREEN, text)) {
            menu.set_branch(menu.wants_branch());
            menu.yield_to_branch();
            m.point(m.rect.x + 40.0, m.rect.y + 42.0);
            sheet(screen, text, &menu, k);
            sheet(screen, text, &m, k);
        }
    });
    let mut rename = new(View::List, (620.0, 360.0), &home.join("Документы").join("Отчёты"));
    settle(&mut rename, text);
    click(&mut rename, 300.0, 115.0, plain, text);
    rename.key(finder::Key::F2, plain);
    let mut search = new(View::Columns, (760.0, 420.0), &home.join("Документы"));
    settle(&mut search, text);
    search.start_search();
    "отч".chars().for_each(|c| search.letter(c));
    settle(&mut search, text);
    let mut menus = Vec::new();
    for (x, items) in [(20.0, finder::menus::file(&rename.facts())), (400.0, finder::menus::edit(&rename.facts())), (760.0, finder::menus::view(&rename.facts())), (1120.0, finder::menus::go(&rename.facts()))] {
        let mut m = Menu::new(items, x, HEIGHT + 3.0, false, SCREEN, text);
        m.dark = dark;
        menus.push(m);
    }
    shot("menus", &mut [(rename, (60.0, 500.0)), (search, (660.0, 440.0))], text, &mut |screen, text| menus.iter().for_each(|m| sheet(screen, text, m, k)));
}
