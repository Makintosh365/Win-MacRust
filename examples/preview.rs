//! Draws the interface over a sample desktop into PNG files, on any system:
//! `cargo run --release --example preview -- out_dir [wallpaper.jpg] [spotlight]`, the last for nothing but Spotlight, or
//! `finder`, `full`, `spread`, `list` (folders in the Dock), `dock` (at the sides), `deeds` (the actions of Spotlight), `bar`
//! (the menu bar and its settings), `switcher`, `displays`, `stage` (Stage Manager) or `control` (Control Center and its
//! editor) for that alone. Use "desktop" for the gallery and This PC on the complete desktop, in both themes.

use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::{Bitmap, app_tile};
use orchard::gfx::canvas::{Canvas, Rect, Rgba, over};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::{Text, Weight};
use orchard::ui::bar::{Bar, HEIGHT, Part, Status};
use orchard::ui::control::{self, Center};
use orchard::ui::dock::{Dock, Grip, Kind, Panes, Tile};
use orchard::ui::find::Name;
use orchard::ui::genie::{Effect, Flight, Shape, Target};
use orchard::ui::menu::{Item, Menu};
use orchard::ui::mission::{self, Can, Desk, Kind as Space, Mission, Sheet};
use orchard::ui::net::{Net, Via};
use orchard::ui::spotlight::{self, App, File, Group, Key, Library, Page, Spotlight, View};
use orchard::ui::time::Moment;

#[path = "pictures/bar.rs"]
mod bar;
#[path = "pictures/control.rs"]
mod controls;
#[path = "pictures/dock.rs"]
mod dock;
#[path = "pictures/displays.rs"]
mod displays;
#[path = "pictures/finder.rs"]
mod finder;
#[path = "pictures/full.rs"]
mod full;
#[path = "pictures/spread.rs"]
mod spread;
#[path = "pictures/deeds.rs"]
mod deeds;
#[path = "pictures/list.rs"]
mod list;
#[path = "pictures/stage.rs"]
mod stage;
#[path = "pictures/switcher.rs"]
mod switcher;

const SCREEN: (f32, f32) = (1440.0, 900.0);

fn wallpaper(w: usize, h: usize, dark: bool) -> Vec<[u8; 4]> {
    let mut px = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            let (x, y) = (i as f32 / w as f32, j as f32 / h as f32);
            let wave = |f: f32, p: f32, a: f32, b: f32| b + a * (x * f + p).sin() + 0.04 * (x * f * 2.3 + p * 1.7).sin();
            let mut c = if dark { [58.0, 24.0, 20.0] } else { [236.0, 178.0, 120.0] };
            let layers: [([f32; 3], f32); 4] = if dark {
                [([112.0, 44.0, 40.0], wave(3.1, 0.4, 0.10, 0.34)), ([140.0, 52.0, 92.0], wave(4.0, 2.0, 0.09, 0.52)), ([96.0, 40.0, 150.0], wave(3.4, 4.0, 0.08, 0.69)), ([40.0, 20.0, 60.0], wave(5.0, 1.0, 0.05, 0.88))]
            } else {
                [([250.0, 160.0, 72.0], wave(3.1, 0.4, 0.10, 0.34)), ([240.0, 128.0, 60.0], wave(4.0, 2.0, 0.09, 0.52)), ([190.0, 104.0, 230.0], wave(3.4, 4.0, 0.08, 0.69)), ([120.0, 96.0, 250.0], wave(5.0, 1.0, 0.05, 0.88))]
            };
            for (col, top) in layers {
                let k = ((y - top) * 220.0).clamp(0.0, 1.0) * (0.86 + 0.14 * ((y - top) * 9.0).clamp(0.0, 1.0));
                for n in 0..3 {
                    c[n] += (col[n] - c[n]) * k;
                }
            }
            px.push([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    px
}

/// Simple made-up app icons: some fill their square, some do not, as on a real Windows desktop.
fn icon(n: usize) -> Bitmap {
    let mut c = Canvas::new(256, 256);
    let hue = [0x1e88f7, 0x34c759, 0xff9f0a, 0xff375f, 0xaf52de, 0x5ac8fa, 0xffd60a, 0x30b0c7, 0x8e8e93, 0x5e5ce6][n % 10];
    let base = Rgba::hex(hue);
    match n % 3 {
        0 => {
            c.gradient(Rect::new(0.0, 0.0, 256.0, 256.0), 40.0, base.mix(Rgba::WHITE, 0.25), base);
            c.fill(Rect::new(68.0, 68.0, 120.0, 120.0), 60.0, Rgba::WHITE);
        }
        1 => {
            c.fill(Rect::new(8.0, 8.0, 240.0, 240.0), 120.0, base);
            c.fill(Rect::new(78.0, 78.0, 100.0, 100.0), 50.0, Rgba::WHITE);
        }
        _ => {
            c.gradient(Rect::new(20.0, 50.0, 216.0, 170.0), 22.0, base.mix(Rgba::WHITE, 0.3), base);
            c.fill(Rect::new(20.0, 34.0, 100.0, 50.0), 16.0, base.mix(Rgba::BLACK, 0.12));
        }
    }
    Bitmap::from_canvas(c)
}

fn stamp(screen: &mut Canvas, c: &Canvas, x: i32, y: i32) {
    for j in 0..c.h {
        for i in 0..c.w {
            let (tx, ty) = (x + i, y + j);
            if tx >= 0 && ty >= 0 && tx < screen.w && ty < screen.h {
                let p = c.px[(j * c.w + i) as usize];
                let w = screen.w;
                over(&mut screen.px[(ty * w + tx) as usize], p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32);
            }
        }
    }
}

fn save(c: &Canvas, path: &str) {
    let rgb: Vec<u8> = c.px.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    image::save_buffer(path, &rgb, c.w as u32, c.h as u32, image::ColorType::Rgb8).unwrap();
    println!("{path}");
}

/// Control Center as it looks when it is at rest, or with its panel for sound open.
fn control_center(screen: &mut Canvas, text: &mut Text, k: f32, dark: bool, panel: bool) {
    let output = |name: &str, device| control::Output { name: name.into(), current: device == control::Device::Speakers, device, ..Default::default() };
    let state = control::State {
        net: Net { via: if panel { Via::Wifi(2) } else { Via::Cable }, internet: true },
        wifi: Some((true, "Домашняя сеть".into())),
        bluetooth: Some(true),
        share: Some("Мои устройства".into()),
        focus: Some(false),
        dark,
        stage: Some(!dark),
        sound: Some(0.72),
        display: Some(0.9),
        media: Some(control::Media { title: "Лунная соната".into(), artist: "Людвиг ван Бетховен".into(), playing: true, art: Some(Arc::new(icon(4))) }),
        outputs: vec![output("Динамики (Realtek Audio)", control::Device::Speakers), output("Наушники", control::Device::Headphones), output("XV322QK KV", control::Device::Screen)],
        ..Default::default()
    };
    let mut c = if panel { Center::panel_of(control::Kind::Sound, state, SCREEN, 1090.0) } else { Center::new(state, control::Layout::default(), SCREEN) };
    (0..60).for_each(|_| {
        c.step(1.0 / 60.0);
    });
    let win = c.window();
    let (w, h) = ((win.w * k) as usize, (win.h * k) as usize);
    let (ox, oy) = ((win.x * k) as i32, (win.y * k) as i32);
    let shot: Vec<[u8; 4]> = (0..w * h).map(|i| screen.px[((i / w) as i32 + oy) as usize * screen.w as usize + (i % w) + ox as usize]).collect();
    let panes = control::Panes::new(&Backdrop::new(w, h, &shot, 14.0 * k), (win.x * k, win.y * k));
    let mut canvas = Canvas::new(w as i32, h as i32);
    let start = Instant::now();
    (0..20).for_each(|_| c.paint(&mut canvas, text, &panes, k));
    println!("control center {w}x{h}: {:.2} ms a frame", start.elapsed().as_secs_f64() * 1000.0 / 20.0);
    stamp(screen, &canvas, ox, oy);
}

/// Some programs, pages of the settings and files to be found.
fn library(dark: bool) -> Library {
    use Group::*;
    let names = [
        ("Блокнот", Work, 3.0), ("Браузер", Internet, 9.0), ("Видеоредактор", Creative, 1.0), ("Заметки", Work, 5.0), ("Затмение 2", Games, 0.0), ("Календарь", Work, 6.0), ("Калькулятор", Tools, 0.0),
        ("Карта символов", Tools, 0.0), ("Код", Develop, 8.0), ("Музыка", Media, 7.0), ("Ножницы", Tools, 0.0), ("Пасьянс", Games, 0.0), ("Подкасты", Media, 0.0), ("Почта", Internet, 4.0), ("Презентации", Work, 0.0),
        ("Проигрыватель", Media, 0.0), ("Рисование", Creative, 0.0), ("Словарь", Work, 0.0), ("Сообщения", Internet, 0.0), ("Таблицы", Work, 0.0), ("Терминал", Develop, 2.0), ("Фоторедактор", Creative, 0.0),
        ("Средство просмотра событий", Tools, 0.0), ("Экранный диктор", Tools, 0.0), ("Экранная лупа", Tools, 0.0),
    ];
    let app = |(i, (name, group, used)): (usize, (&str, Group, f32))| App {
        id: name.into(),
        target: name.into(),
        name: name.into(),
        icon: Some(Arc::new(app_tile(&icon(i * 7 + i / 3), dark))),
        group,
        used,
        key: Name::new(name),
    };
    let page = |name: &'static str| Page { uri: "ms-settings:", name, keys: vec![Name::new(name)] };
    Library { apps: names.into_iter().enumerate().map(app).collect(), pages: ["Звук", "Экран", "Экран блокировки", "Электропитание"].map(page).into(), gear: Some(Arc::new(app_tile(&icon(8), dark))), ..Library::default() }
}

/// Spotlight as it is after something was done with it and `seconds` have passed.
#[allow(clippy::too_many_arguments)]
fn spotlight(paper: &[[u8; 4]], text: &mut Text, k: f32, dark: bool, view: View, act: impl Fn(&mut Spotlight, &mut Text), seconds: f32, path: &str) {
    let mut s = Spotlight::new(View::All, Arc::new(library(dark)), SCREEN, SCREEN.1 - 80.0, 0);
    let win = s.window();
    let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
    let (ox, oy) = ((win.x * k) as i32, (win.y * k) as i32);
    let mut screen = Canvas { w: (SCREEN.0 * k) as i32, h: (SCREEN.1 * k) as i32, px: paper.to_vec() };
    let shot: Vec<[u8; 4]> = (0..w * h).map(|i| screen.px[((i / w + oy) * screen.w + i % w + ox) as usize]).collect();
    let panes = spotlight::Panes::new(&Backdrop::new(w as usize, h as usize, &shot, spotlight::BLUR * k), dark, w, h);
    let run = |s: &mut Spotlight, seconds: f32| (0..(seconds * 240.0).round() as i32).for_each(|_| {
        s.step(1.0 / 240.0);
    });
    act(&mut s, text);
    run(&mut s, 1.5);
    let mut canvas = Canvas::new(w, h);
    if view != View::All {
        s.set_view(view);
        run(&mut s, seconds);
    }
    let start = Instant::now();
    (0..20).for_each(|_| s.paint(&mut canvas, text, &panes, k));
    let still = start.elapsed().as_secs_f64() * 1000.0 / 20.0;
    s.paint(&mut canvas, text, &panes, k);
    stamp(&mut screen, &canvas, ox, oy);
    // And while all of its edges move.
    s.set_view(if view == View::Apps { View::All } else { View::Apps });
    let (mut worst, mut all, n) = (0.0f64, 0.0, 40);
    for _ in 0..n {
        s.step(1.0 / 144.0);
        let start = Instant::now();
        s.paint(&mut canvas, text, &panes, k);
        let took = start.elapsed().as_secs_f64() * 1000.0;
        (worst, all) = (worst.max(took), all + took);
    }
    println!("spotlight {w}x{h}: {still:.2} ms a frame at rest, {:.2} while it grows or shrinks, {worst:.2} at worst", all / n as f64);
    save(&screen, path);
}

fn spotlights(paper: &[[u8; 4]], text: &mut Text, k: f32, dark: bool, out: &str) {
    let tone = if dark { "dark" } else { "light" };
    let file = |name: &str, note: &str, folder| File { path: name.into(), name: name.into(), note: note.into(), folder, icon: None, key: Name::new(name) };
    let mut one = |name: &str, view: View, seconds: f32, act: &dyn Fn(&mut Spotlight, &mut Text)| spotlight(paper, text, k, dark, view, act, seconds, &format!("{out}/{tone}-spotlight-{name}.png"));
    let button = (SCREEN.0 * 0.5 + 226.0, 160.0);
    one("field", View::All, 0.0, &|s, text| {
        (0..2).for_each(|i| s.point(button.0 + i as f32 * 4.0, button.1, false, text));
    });
    one("typing", View::All, 0.0, &|_, _| {});
    one("results", View::All, 0.0, &|s, _| {
        s.insert("за");
        s.take(s.asked(), vec![file("Заметки с собрания.docx", "Сегодня, 9:32 · Документы", false), file("Заказы", "24.12.2026, 15:41 · Рабочий стол", true), file("Отчёт за год.xlsx", "12.11.2026, 10:05 · Работа", false)]);
    });
    one("sum", View::All, 0.0, &|s, _| s.insert("12*3,5"));
    one("merge", View::Apps, 0.034, &|s, text| {
        (0..2).for_each(|i| s.point(button.0 + i as f32 * 4.0, button.1, false, text));
    });
    one("apps", View::Apps, 1.0, &|_, _| {});
    one("found", View::All, 0.0, &|s, _| {
        s.set_view(View::Apps);
        s.insert("э");
        s.key(Key::Right, Default::default());
    });
    one("scrolled", View::All, 0.0, &|s, _| {
        s.set_view(View::Apps);
        (0..5).for_each(|_| s.key(Key::Down, Default::default()));
    });
}

/// Draws an open menu on the screen, in front of what is there.
fn sheet<C: Clone>(screen: &mut Canvas, text: &mut Text, menu: &Menu<C>, k: f32) {
    let win = menu.window();
    let (w, h) = ((win.w * k) as usize, (win.h * k) as usize);
    let (x, y) = ((win.x * k) as i32, (win.y * k) as i32);
    let at = |i: usize| screen.px[((((i / w) as i32 + y).clamp(0, screen.h - 1)) * screen.w + ((i % w) as i32 + x).clamp(0, screen.w - 1)) as usize];
    let shot: Vec<[u8; 4]> = (0..w * h).map(at).collect();
    let mut c = Canvas::new(w as i32, h as i32);
    let pane = menu.pane(&Backdrop::new(w, h, &shot, 14.0 * k));
    menu.paint(&mut c, text, &pane, k);
    stamp(screen, &c, x, y);
}

/// A stand-in for a window: a sheet with a title and some lines.
fn window_sheet(screen: &mut Canvas, text: &mut Text, r: Rect, title: &str, hue: u32, k: f32) {
    // The frames show windows of every size with everything in them just as much smaller.
    let s = r.w / 1000.0;
    let (px, base) = (r.scale(k), Rgba::hex(hue));
    screen.fill(px, 9.0 * k * s.max(0.4), Rgba::hex(0xf7f7f9));
    screen.fill(Rect::new(r.x, r.y, r.w, 44.0 * s).scale(k), 9.0 * k * s.max(0.4), base.mix(Rgba::WHITE, 0.2));
    screen.fill(Rect::new(r.x, r.y + 30.0 * s, r.w, 14.0 * s).scale(k), 0.0, base.mix(Rgba::WHITE, 0.2));
    let line = text.line_within(title, 20.0 * s * k, Weight::SemiBold, px.w * 0.8);
    text.draw_centered(screen, &line, px.cx() - line.width * 0.5, px.y + 22.0 * s * k, Rgba::WHITE);
    for i in 0..((r.h / s - 90.0) / 34.0).max(0.0) as usize {
        let w = [0.8, 0.62, 0.9, 0.4, 0.74][i % 5];
        screen.fill(Rect::new(r.x + 40.0 * s, r.y + (70.0 + 34.0 * i as f32) * s, (r.w - 80.0 * s) * w, 12.0 * s).scale(k), 4.0 * s * k, base.mix(Rgba::hex(0xd8dade), 0.8));
    }
}

/// Mission Control with stand-ins for the windows: on its way, open with a lit window, with its strip unfolded, and with
/// nothing to show.
fn overview(paper: &[[u8; 4]], behind: &Backdrop, dock: &Dock, bar: &mut Bar, text: &mut Text, out: &str, k: f32) {
    let dark = dock.dark;
    let panes = Panes::new(behind, dark);
    let tone = if dark { "dark" } else { "light" };
    let homes = [
        ("Отчёт за декабрь.docx", Rect::new(87.0, 30.0, 1263.0, 770.0), 0x2b7cd3),
        ("Настройки", Rect::new(95.0, 186.0, 760.0, 534.0), 0x6e6e73),
        ("Музыка", Rect::new(980.0, 60.0, 420.0, 560.0), 0xfa2d48),
        ("Терминал", Rect::new(500.0, 420.0, 640.0, 380.0), 0x3a3a3c),
        ("Очень длинное название страницы в браузере, которое нигде не помещается", Rect::new(0.0, 26.0, 1440.0, 790.0), 0x34a853),
    ];
    let (w, h) = ((SCREEN.0 * k) as usize, (SCREEN.1 * k) as usize);
    let small = {
        let (sw, sh) = (w / 4, h / 4);
        let px = (0..sw * sh).map(|i| paper[(i / sw * 4 + 1) * w + i % sw * 4 + 1]).collect();
        Bitmap::new(sw, sh, px)
    };
    let icons: Vec<Arc<Bitmap>> = (0..homes.len()).map(|i| Arc::new(app_tile(&icon(i + 2), dark))).collect();
    for (name, count, pointer, time) in [("way", 5, None, 0.15), ("open", 2, Some((900.0, 500.0)), 0.6), ("lit", 5, Some((300.0, 640.0)), 0.6), ("spaces", 5, Some((720.0, 60.0)), 1.0), ("hand", 5, Some((540.0, 40.0)), 1.0), ("none", 0, None, 0.6)] {
        let windows = homes.iter().take(count).enumerate().map(|(i, (title, home, _))| mission::Window { id: i as isize, home: *home, title: title.to_string(), icon: Some(icons[i].clone()) });
        let mut m = Mission::new(windows.collect(), SCREEN, HEIGHT, dock.rest().y);
        let part = |r: Rect| Rect::new(r.x / SCREEN.0, r.y / SCREEN.1, r.w / SCREEN.0, r.h / SCREEN.1);
        let sheets = |from: usize, to: usize| homes[from.min(count)..to.min(count)].iter().zip(&icons[from..]).map(|(h, i)| Sheet { window: 0, rect: part(h.1), icon: Some(i.clone()) }).collect();
        let desk = |name: Option<&str>, kind, sheets| Desk { name: name.map(Into::into), kind, sheets, key: 0 };
        let whole = |x: f32, w: f32, i: usize| Sheet { window: 0, rect: Rect::new(x, 0.0, w, 1.0), icon: Some(icons[i].clone()) };
        let desks = vec![
            desk(None, Space::Desktop, sheets(0, 5)),
            desk(Some("Проигрыватель"), Space::Full, vec![whole(0.0, 1.0, 3)]),
            desk(Some("Работа"), Space::Desktop, sheets(1, 3)),
            desk(Some("Safari и Заметки"), Space::Pair, vec![whole(0.0, 0.497, 1), whole(0.503, 0.497, 2)]),
            desk(None, Space::Desktop, Vec::new()),
        ];
        m.set_desks(desks.into_iter().take(if count == 2 { 1 } else { 5 }).collect(), 0, Can { change: true }, text);
        m.point(pointer);
        (0..(time * 100.0) as usize).for_each(|_| {
            m.step(0.01);
        });
        if name == "hand" {
            // The last desktop is on its way to the left.
            let from = (1040.0, 100.0);
            m.point(Some(from));
            m.press(from);
            for i in 1..=60 {
                m.point(Some((from.0 - 5.6 * i as f32, from.1)));
                m.step(0.01);
            }
        }
        let mut screen = Canvas { w: w as i32, h: h as i32, px: paper.to_vec() };
        let places: Vec<(isize, Rect)> = m.places().collect();
        for (id, r) in places.iter().rev() {
            let (title, _, hue) = homes[*id as usize];
            window_sheet(&mut screen, text, *r, title, hue, k);
        }
        let sheet = m.sheet(behind, k);
        let mut c = Canvas::new(w as i32, (m.strip_room() * k).ceil() as i32);
        let start = Instant::now();
        (0..20).for_each(|_| m.paint_strip(&mut c, text, &sheet, Some(&small), k));
        println!("strip {}x{}: {:.2} ms a frame", c.w, c.h, start.elapsed().as_secs_f64() * 1000.0 / 20.0);
        stamp(&mut screen, &c, 0, 0);
        if let Some((_, (x, y))) = m.cross() {
            let side = (2.0 * mission::CROSS_ROOM * k).round() as i32;
            let mut c = Canvas::new(side, side);
            mission::paint_cross(&mut c, k);
            stamp(&mut screen, &c, ((x - mission::CROSS_ROOM) * k).round() as i32, ((y - mission::CROSS_ROOM) * k).round() as i32);
        }
        if let Some((_, r)) = m.lit() {
            let r = r.scale(k);
            for part in mission::ring(r, k) {
                let mut c = Canvas::new(part.w as i32, part.h as i32);
                mission::paint_ring(&mut c, part, r, k);
                stamp(&mut screen, &c, part.x as i32, part.y as i32);
            }
        }
        if let Some(caption) = m.caption(text) {
            let win = caption.window();
            let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            caption.paint(&mut c, text, dark, k);
            stamp(&mut screen, &c, (win.x * k).round() as i32, (win.y * k).round() as i32);
        }
        let win = dock.window();
        let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        dock.paint(&mut c, text, &panes, k);
        stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
        let mut c = Canvas::new(w as i32, (HEIGHT * k) as i32);
        bar.paint(&mut c, text, k);
        stamp(&mut screen, &c, 0, 0);
        save(&screen, &format!("{out}/{tone}-mission-{name}.png"));
    }
}

/// A made-up window: a title, a list at the side and rows of text with pictures.
fn window(w: i32, h: i32, text: &mut Text) -> Bitmap {
    let mut c = Canvas::new(w, h);
    let (wide, high) = (w as f32, h as f32);
    c.fill(Rect::new(0.0, 0.0, wide, high), 0.0, Rgba::hex(0xf7f7f9));
    c.fill(Rect::new(0.0, 0.0, wide * 0.2, high), 0.0, Rgba::hex(0xe4e6ec));
    c.fill(Rect::new(0.0, 0.0, wide, 34.0), 0.0, Rgba::hex(0xd9dce4));
    let title = text.line("Заметки", 14.0, Weight::Medium);
    text.draw_centered(&mut c, &title, 16.0, 17.0, Rgba::BLACK.alpha(0.8));
    for (i, sign) in ["—", "□", "✕"].iter().enumerate() {
        let l = text.line(sign, 14.0, Weight::Regular);
        text.draw_centered(&mut c, &l, wide - 120.0 + i as f32 * 42.0, 17.0, Rgba::BLACK.alpha(0.7));
    }
    for i in 0..((high - 60.0) / 46.0) as usize {
        let y = 50.0 + i as f32 * 46.0;
        c.fill(Rect::new(14.0, y + 6.0, wide * 0.2 - 28.0, 22.0), 6.0, if i == 1 { Rgba::hex(0x1e78f7) } else { Rgba::BLACK.alpha(0.06) });
        c.image(Rect::new(wide * 0.2 + 18.0, y, 34.0, 34.0), &icon(i), 1.0, 0.0);
        let l = text.line(&format!("Строка {} обычного окна, по которой видно, как оно гнётся", i + 1), 15.0, Weight::Regular);
        text.draw_centered(&mut c, &l, wide * 0.2 + 66.0, y + 17.0, Rgba::BLACK.alpha(0.8));
        c.fill(Rect::new(wide * 0.2 + 18.0, y + 40.0, wide * 0.8 - 36.0, 1.0), 0.0, Rgba::BLACK.alpha(0.12));
    }
    Bitmap::from_canvas(c)
}

/// Draws a window in one of the shapes it takes on its way. On Windows the graphics card does the same (`win/warp.rs`).
fn warp(screen: &mut Canvas, picture: &Bitmap, s: &Shape) {
    let b = s.bounds();
    let l = picture.level(picture.full().h as f32 * (s.bottom - s.top) / picture.full().w.min(picture.full().h) as f32);
    for y in (b.y.floor() as i32).max(0)..(b.bottom().ceil() as i32).min(screen.h) {
        let at = y as f32 + 0.5;
        let ((left, right), v) = (s.sides(at), s.row(at).clamp(0.0, 0.999));
        let part = (at - s.top + 0.5).min(s.bottom - at + 0.5).clamp(0.0, 1.0);
        for x in (left.floor() as i32).max(0)..(right.ceil() as i32).min(screen.w) {
            let cover = (x as f32 + 1.0 - left).min(right - x as f32).clamp(0.0, 1.0) * part;
            // A pixel of the narrow part shows many columns.
            let mut sum = [0.0f32; 3];
            for i in 0..8 {
                let u = ((x as f32 + (i as f32 + 0.5) / 8.0 - left) / (right - left).max(0.1)).clamp(0.0, 0.999);
                let p = l.px[(v * l.h as f32) as usize * l.w + (u * l.w as f32) as usize];
                (0..3).for_each(|n| sum[n] += p[n] as f32 / 8.0);
            }
            let i = (y * screen.w + x) as usize;
            over(&mut screen.px[i], sum[0] * cover, sum[1] * cover, sum[2] * cover, 255.0 * cover);
        }
    }
}

/// A window on its way into the Dock and back, at the moments of the frames of the recordings from a Mac: scenes 82, 83
/// and 85 for Genie, 86 and 88 for Scale.
fn flights(out: &str, paper: &[[u8; 4]], dock: &Dock, panes: &Panes, text: &mut Text, k: f32) {
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let place = Rect::new(141.0, 34.0, 870.0, 670.0);
    let picture = window((place.w * k) as i32, (place.h * k) as i32, text);
    let to = Target { icon: dock.icon("Терминал").expect("an icon"), edge: dock.rest().y, side: Default::default() };
    let ways: [(&str, Effect, [f32; 6], [f32; 6]); 2] = [
        ("genie", Effect::Genie, [161.0, 165.0, 169.0, 174.0, 177.0, 181.0].map(|f| (f - 157.0) / 60.0), [288.0, 293.0, 296.0, 300.0, 306.0, 312.0].map(|f| (f - 282.0) / 60.0)),
        ("scale", Effect::Scale, [0.018, 0.038, 0.076, 0.116, 0.175, 0.24], [0.02, 0.078, 0.118, 0.157, 0.197, 0.25]),
    ];
    let win = dock.window();
    let mut plate = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
    dock.paint(&mut plate, text, panes, k);
    for (name, effect, down, up) in ways {
        // Two columns with the way in, two with the way out, each frame at a quarter of its size.
        let mut sheet = Canvas::new(w, h * 3 / 4);
        for (n, (into, seconds)) in down.iter().map(|t| (true, *t)).chain(up.iter().map(|t| (false, *t))).enumerate() {
            let mut f = Flight::new(effect, place, into);
            f.step(seconds);
            let mut screen = Canvas { w, h, px: paper.to_vec() };
            warp(&mut screen, &picture, &f.shape(&to).scale(k));
            stamp(&mut screen, &plate, (win.x * k) as i32, (win.y * k) as i32);
            let small = Bitmap::from_canvas(screen);
            let small = small.level((w / 4) as f32);
            let (column, row) = (n / 6 * 2 + n % 6 % 2, n % 6 / 2);
            for y in 0..small.h {
                let from = (row * small.h + y) * sheet.w as usize + column * small.w;
                sheet.px[from..from + small.w].copy_from_slice(&small.px[y * small.w..(y + 1) * small.w]);
            }
        }
        save(&sheet, &format!("{out}/{name}.png"));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().map_or("target/preview", |s| s.as_str());
    std::fs::create_dir_all(out).unwrap();
    let k = 2.0;
    let (w, h) = ((SCREEN.0 * k) as usize, (SCREEN.1 * k) as usize);
    let mut text = Text::new();
    let groups = ["spotlight", "finder", "full", "spread", "list", "dock", "bar", "switcher", "displays", "deeds", "stage", "control", "desktop"];
    let all = !args.iter().skip(1).any(|s| groups.contains(&s.as_str()));
    let wanted = |group: &str| all || args.iter().skip(1).any(|arg| arg == group);
    for dark in [false, true] {
        let paper = match args.get(1).filter(|a| !groups.contains(&a.as_str())) {
            Some(p) => {
                let i = image::open(p).unwrap().resize_to_fill(w as u32, h as u32, image::imageops::FilterType::Triangle).to_rgba8();
                i.pixels().map(|p| [p[2], p[1], p[0], 255]).collect()
            }
            None => wallpaper(w, h, dark),
        };
        let (tone, behind) = (if dark { "dark" } else { "light" }, Backdrop::new(w, h, &paper, 11.0 * k));
        if wanted("control") {
            controls::pictures(out, tone, &paper, &behind, &mut text, k);
        }
        if wanted("deeds") {
            deeds::pictures(out, tone, &paper, library(dark), &mut text, k);
        }
        if wanted("switcher") {
            switcher::pictures(out, tone, &paper, &mut text, k);
        }
        if wanted("bar") {
            bar::pictures(out, tone, &paper, &behind, &mut text, k);
        }
        if wanted("spotlight") {
            spotlights(&paper, &mut text, k, dark, out);
        }
        if wanted("finder") {
            finder::pictures(out, tone, &paper, &behind, &mut text, k);
        }
        if !["dock", "desktop", "displays", "stage", "spread", "list", "full"].iter().any(|g| wanted(g)) {
            continue;
        }
        let panes = Panes::new(&behind, dark);
        let mut dock = Dock::new(56.0, 104.0, SCREEN);
        dock.dark = dark;
        let names = ["Finder", "Приложения", "Браузер", "Почта", "Музыка", "Заметки", "Терминал", "Настройки", "Код", "Календарь", "|", "Корзина"];
        let tiles: Vec<Tile> = names
                .iter()
                .enumerate()
                .map(|(i, n)| Tile {
                    key: n.to_string(),
                    name: n.to_string(),
                    kind: if *n == "|" { Kind::Separator } else { Kind::App },
                    icon: Some(Arc::new(match *n {
                        "Finder" => orchard::ui::art::files(),
                        "Приложения" => orchard::ui::art::apps(dark),
                        "Корзина" => orchard::ui::art::trash(false),
                        _ => app_tile(&icon(i), dark),
                    })),
                    running: [0, 2, 5, 6].contains(&i),
                    count: match i { 3 => 4, 9 => 157, _ => 0 },
                    grip: if (2..10).contains(&i) { Grip::Kept } else { Grip::Fixed },
                })
                .collect();
        dock.set_tiles(tiles.clone());
        if wanted("dock") {
            dock::pictures(out, tone, &paper, &behind, &tiles, &mut text, k);
            dock::questions(out, tone, &paper, &behind, &tiles, &mut text, k);
        }
        if wanted("displays") {
            displays::pictures(out, tone, &tiles, &mut text);
        }
        let mut bar = Bar::new(SCREEN.0);
        bar.light_text = behind.light_between(0.0, HEIGHT * k) < 0.62;
        let now = Moment { weekday: 4, day: 24, month: 12, hour: 17, minute: 5, second: 0 };
        bar.status = Status { app: "Finder".into(), now, battery: Some((0.82, dark)), net: Some(Net { via: if dark { Via::Cable } else { Via::Wifi(2) }, internet: true }), volume: Some(Some(2)) };
        bar.arrange(&mut text);
        bar.settle();
        if wanted("stage") {
            stage::pictures(out, tone, &paper, &mut bar, &mut text, k);
        }
        if wanted("spread") {
            spread::pictures(out, tone, &paper, &panes, &tiles, &mut text, k);
        }
        if wanted("list") || wanted("desktop") {
            let mut more = tiles.clone();
            more.insert(11, Tile { key: "Загрузки".into(), name: "Загрузки".into(), icon: Some(Arc::new(list::icon())), grip: Grip::Shelf, ..tiles[11].clone() });
            dock.set_tiles(more.clone());
            for _ in 0..120 {
                dock.step(1.0 / 60.0, None);
            }
            if wanted("list") {
                list::pictures(out, tone, &paper, &behind, &mut dock, "Загрузки", &mut text, k);
            }
            if wanted("desktop") {
                more.insert(more.len() - 1, dock::window_tile(&tiles));
                let mut row = Dock::new(56.0, 104.0, SCREEN);
                row.dark = dark;
                row.set_tiles(more);
                // Finder is frontmost in both previews, so its Go menu is visible.
                // Keep this separate from the bar shared with the animation sheets.
                let mut finder_bar = Bar::new(SCREEN.0);
                finder_bar.status = bar.status.clone();
                finder_bar.light_text = bar.light_text;
                finder_bar.dark = dark;
                finder_bar.go = true;
                finder_bar.arrange(&mut text);
                finder_bar.settle();
                let mut top = Canvas::new(w as i32, (HEIGHT * k) as i32);
                finder_bar.paint(&mut top, &mut text, k);
                let win = row.window();
                let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
                row.paint(&mut c, &mut text, &panes, k);
                let dock_at = ((win.x * k).round() as i32, (win.y * k).round() as i32);
                for (scene, at) in [("desktop", (210.0, 85.0)), ("desktop-computer", (200.0, 92.0))] {
                    let mut screen = Canvas { w: w as i32, h: h as i32, px: paper.clone() };
                    let mut f = if scene == "desktop" { finder::gallery(&mut text, dark) } else { finder::computer(&mut text, dark) };
                    finder::put_finder(&mut screen, &mut text, &mut f, &behind, at, k);
                    stamp(&mut screen, &top, 0, 0);
                    stamp(&mut screen, &c, dock_at.0, dock_at.1);
                    save(&screen, &format!("{out}/{tone}-{scene}.png"));
                }
            }
        }
        if !wanted("full") {
            continue;
        }
        dock.set_tiles(tiles.clone());
        for _ in 0..120 {
            dock.step(1.0 / 60.0, None);
        }
        full::pictures(out, tone, &paper, &behind, &mut dock, &mut bar, &mut text, k);
        if !all {
            continue;
        }
        for (name, at) in [("rest", None), ("hover", Some(640.0f32)), ("edge", Some(405.0))] {
            let pointer = at.map(|x| (x, 860.0));
            (0..120).for_each(|_| {
                dock.step(1.0 / 60.0, pointer);
            });
            // With its menu open an icon is dark and has no name.
            dock.held = name == "edge";
            dock.press((name == "edge").then_some("Finder"));
            dock.step(0.001, pointer);
            let mut screen = Canvas { w: w as i32, h: h as i32, px: paper.clone() };
            let win = dock.window();
            let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
            dock.paint(&mut c, &mut text, &panes, k);
            if name == "hover" {
                let t = Instant::now();
                (0..60).for_each(|_| dock.paint(&mut c, &mut text, &panes, k));
                println!("dock {}x{}: {:.2} ms a frame", c.w, c.h, t.elapsed().as_secs_f64() * 1000.0 / 60.0);
            }
            stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
            bar.open = (name == "hover").then_some(Part::Logo);
            let mut c = Canvas::new(w as i32, (HEIGHT * k) as i32);
            bar.paint(&mut c, &mut text, k);
            stamp(&mut screen, &c, 0, 0);
            if name == "hover" {
                let items = vec![
                    Item::new("Об этом компьютере", 0),
                    Item::separator(),
                    Item::new("Системные настройки…", 0),
                    Item::new("Магазин приложений", 0),
                    Item::separator(),
                    Item::new("Завершить принудительно…", 0).hint("Ctrl+Shift+Esc"),
                    Item::separator(),
                    Item::new("Режим сна", 0),
                    Item::new("Перезагрузить…", 0),
                    Item::new("Выключить…", 0),
                    Item::separator(),
                    Item::new("Заблокировать экран", 0).hint("Win+L"),
                    Item::dead("Недоступный пункт"),
                ];
                let mut menu = Menu::new(items, 10.0, HEIGHT + 3.0, false, SCREEN, &mut text);
                menu.dark = dark;
                menu.point(80.0, HEIGHT + 3.0 + 6.0 + 24.0 + 11.0 + 10.0);
                (0..60).for_each(|_| {
                    menu.step(1.0 / 60.0);
                });
                sheet(&mut screen, &mut text, &menu, k);
            }
            if name == "edge" {
                let items = vec![Item::new("Письмо от Анны", 0).checked(true), Item::separator(), Item::new("Оставить в Dock", 0).checked(true), Item::new("Скрыть", 0), Item::new("Завершить", 0)];
                let (_, r) = dock.hit(405.0, 860.0).expect("an icon");
                let mut menu = Menu::new(items, r.cx(), r.y - 24.0, true, SCREEN, &mut text);
                menu.dark = dark;
                sheet(&mut screen, &mut text, &menu, k);
            }
            if name != "hover" {
                control_center(&mut screen, &mut text, k, dark, name == "edge");
            }
            save(&screen, &format!("{out}/{tone}-{name}.png"));
        }
        dock.held = false;
        dock.press(None);
        bar.open = None;
        (0..60).for_each(|_| {
            dock.step(1.0 / 60.0, None);
        });
        overview(&paper, &behind, &dock, &mut bar, &mut text, out, k);
        if !dark {
            flights(out, &paper, &dock, &panes, &mut text, k);
        }
        // An app in the middle of its hop with its name, and a new one half way into the Dock.
        let on = Some((dock.rest().x + 5.0 + 56.0 * 3.5, 860.0));
        (0..60).for_each(|_| {
            dock.step(1.0 / 60.0, on);
        });
        dock.launch("Почта");
        let mut more = tiles.clone();
        more.insert(10, Tile { key: "Новое".into(), name: "Новое".into(), running: true, ..tiles[8].clone() });
        dock.set_tiles(more);
        (0..24).for_each(|_| {
            dock.step(1.0 / 120.0, on);
        });
        let mut screen = Canvas { w: w as i32, h: h as i32, px: paper.clone() };
        let win = dock.window();
        let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        dock.paint(&mut c, &mut text, &panes, k);
        stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
        save(&screen, &format!("{out}/{tone}-start.png"));
        // One icon on its way along the row, over its neighbours, and another above the Dock, about to be removed.
        for (name, key, to, wait) in [("move", "Терминал", (-88.0, 0.0), 0.1), ("remove", "Заметки", (40.0, -190.0), 0.8)] {
            dock.set_tiles(tiles.clone());
            (0..120).for_each(|_| {
                dock.step(1.0 / 60.0, None);
            });
            let (_, r) = (0..200).find_map(|x| dock.hit(400.0 + x as f32 * 4.0, 860.0).filter(|h| h.0.key == key)).expect("an icon");
            dock.lift(key, (r.cx(), r.cy()));
            dock.carry((r.cx() + to.0, r.cy() + to.1));
            (0..(wait * 100.0) as i32).for_each(|_| {
                dock.step(0.01, None);
            });
            let mut screen = Canvas { w: w as i32, h: h as i32, px: paper.clone() };
            let win = dock.window();
            let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
            dock.paint(&mut c, &mut text, &panes, k);
            stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
            let win = dock.carried_window().expect("it is in the hand");
            let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
            dock.paint_carried(&mut c, &mut text, &panes.label, "Удалить", k);
            stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
            save(&screen, &format!("{out}/{tone}-{name}.png"));
            dock.drop(true);
            (0..60).for_each(|_| {
                dock.step(0.01, None);
            });
        }
    }
}
