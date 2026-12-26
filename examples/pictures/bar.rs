//! The menu bar with everything its right end can show, and the window with its settings.

use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::canvas::{Canvas, Rect};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::bar::{self, Bar, HEIGHT, Part, Status, Title};
use orchard::ui::menu::{Item, Menu};
use orchard::ui::net::{Net, Via};
use orchard::ui::prefs::{Act, Base, Facts, Prefs, RADIUS, Window};
use orchard::ui::time::{Clock, Moment};

use super::{SCREEN, save, sheet, stamp};

const NOW: Moment = Moment { weekday: 4, day: 24, month: 12, hour: 17, minute: 5, second: 42 };

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, text: &mut Text, k: f32) {
    rows(out, tone, paper, behind, text, k);
    menus(out, tone, paper, behind, text, k);
    windows(out, tone, paper, behind, text, k);
}

/// The right half of the bar, one state under the other.
fn rows(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let (w, h) = ((SCREEN.0 * k) as i32, (HEIGHT * k) as i32);
    let ground = Arc::new(bar::paper(behind, dark, w, k));
    let net = |via, internet| Some(Net { via, internet });
    let make = |net, clock: Clock, grounded| {
        let mut b = Bar::new(SCREEN.0);
        (b.light_text, b.dark, b.grounded, b.clock) = (behind.light_between(0.0, HEIGHT * k) < 0.62, dark, grounded, clock);
        b.paper = Some(ground.clone());
        b.status = Status { app: "Finder".into(), now: NOW, battery: Some((0.82, dark)), net, volume: Some(Some(2)) };
        b
    };
    let c = Clock::default();
    let mut all: Vec<Bar> = [net(Via::Cable, true), net(Via::Cable, false), net(Via::Wifi(2), true), net(Via::Wifi(0), true), net(Via::Wifi(2), false), net(Via::Idle, false), net(Via::Nothing, false)]
        .map(|n| make(n, c, false))
        .into();
    let cable = net(Via::Cable, true);
    all.extend([
        make(cable, c, true),
        make(cable, Clock { seconds: true, ..c }, true),
        make(cable, Clock { seconds: true, hours24: Some(false), ..c }, false),
        make(cable, Clock { weekday: false, date: orchard::ui::time::Date::Never, ..c }, false),
        make(cable, Clock { analog: true, ..c }, false),
    ]);
    let gap = (6.0 * k) as i32;
    let mut sheet = Canvas::new(w / 2, (h + gap) * (all.len() as i32 + 5));
    let mut row = |b: &mut Bar, text: &mut Text, i: i32| {
        let mut screen = Canvas { w, h, px: paper[..(w * h) as usize].to_vec() };
        let mut c = Canvas::new(w, h);
        b.paint(&mut c, text, k);
        stamp(&mut screen, &c, 0, 0);
        stamp(&mut sheet, &screen, -w / 2, i * (h + gap));
    };
    for (i, b) in all.iter_mut().enumerate() {
        b.arrange(text);
        b.settle();
        row(b, text, i as i32);
    }
    // A sign on its way: 0.1, 0.2 and 0.4 seconds after it was asked for, as in frames 15390, 15393 and 15399.
    let mut b = make(cable, c, false);
    b.signs.network = false;
    b.arrange(text);
    b.settle();
    b.signs.network = true;
    b.arrange(text);
    for (n, dt) in [0.1, 0.1, 0.2].into_iter().enumerate() {
        (0..(dt * 1000.0) as i32).for_each(|_| {
            b.step(0.001);
        });
        row(&mut b, text, (all.len() + n) as i32);
    }
    // The ground is seen best over a pattern, as on frames 6512 and 6523.
    let pattern: Vec<[u8; 4]> = (0..w * h).map(|i| if (i % w / 18 + (i / w + i % w / 4) / 14) % 2 == 0 { [98, 210, 171, 255] } else { [119, 228, 190, 255] }).collect();
    let smooth = Arc::new(bar::paper(&Backdrop::new(w as usize, h as usize, &pattern, 11.0 * k), dark, w, k));
    for (n, grounded) in [false, true].into_iter().enumerate() {
        let mut b = make(cable, c, grounded);
        (b.paper, b.light_text) = (Some(smooth.clone()), false);
        b.arrange(text);
        b.settle();
        let mut screen = Canvas { w, h, px: pattern.clone() };
        let mut c = Canvas::new(w, h);
        b.paint(&mut c, text, k);
        stamp(&mut screen, &c, 0, 0);
        stamp(&mut sheet, &screen, -w / 2, (all.len() + 3 + n) as i32 * (h + gap));
    }
    save(&sheet, &format!("{out}/{tone}-bar.png"));
    let mut c = Canvas::new(w, h);
    let start = Instant::now();
    for i in 0..60 {
        all[8].tick(Moment { second: i % 60, ..NOW }, text);
        all[8].paint(&mut c, text, k);
    }
    println!("bar {w}x{h} with seconds: {:.2} ms for each", start.elapsed().as_secs_f64() * 1000.0 / 60.0);
}

/// The bar with the titles of a program: with one of its menus open, with more than fit, and while they come.
fn menus(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let of = |names: &[&str]| names.iter().map(|n| Title { text: n.to_string(), opens: true, dead: *n == "Макрос" }).collect::<Vec<_>>();
    let notes = of(&["Файл", "Правка", "Поиск", "Вид", "Кодировки", "Синтаксис", "Опции", "Макрос", "Запуск", "Плагины", "Вкладки", "Справка"]);
    let long: Vec<Title> = (0..2).flat_map(|_| notes.clone()).collect();
    for (name, titles, app) in [("open", &notes, "Notepad++"), ("more", &long, "Notepad++"), ("turn", &notes, "Блокнот")] {
        let mut b = Bar::new(SCREEN.0);
        (b.light_text, b.dark) = (behind.light_between(0.0, HEIGHT * k) < 0.62, dark);
        b.status = Status { app: app.into(), now: NOW, battery: Some((0.82, false)), net: Some(Net { via: Via::Cable, internet: true }), volume: Some(Some(2)) };
        b.arrange(text);
        b.settle();
        b.set_own(titles.clone(), name == "turn", text);
        b.step(0.09);
        let mut screen = Canvas { w: (SCREEN.0 * k) as i32, h: (SCREEN.1 * k) as i32, px: paper.to_vec() };
        let part = if name == "more" { Part::More } else { Part::Own(3) };
        b.open = (name != "turn").then_some(part);
        let mut c = Canvas::new(screen.w, (HEIGHT * k) as i32);
        b.paint(&mut c, text, k);
        stamp(&mut screen, &c, 0, 0);
        if let Some(r) = b.place(part).filter(|_| name != "turn") {
            let items = if name == "more" {
                b.hidden().iter().map(|t| Item::leading(t.1.clone(), 0)).collect()
            } else {
                let size = vec![Item::new("Крупнее", 0).hint("Ctrl+Num +"), Item::new("Мельче", 0).hint("Ctrl+Num -"), Item::separator(), Item::new("Обычный", 0).hint("Ctrl+Num /")];
                vec![
                    Item::new("Поверх всех окон", 0),
                    Item::new("Во весь экран", 0).hint("F11"),
                    Item::separator(),
                    Item::leading("Масштаб", 1).with(size),
                    Item::new("Перенос строк", 0).checked(true),
                    Item::new("Свернуть всё", 0).hint("Alt+0"),
                    Item::dead("Просмотр в браузере"),
                ]
            };
            let mut m = Menu::new(items, r.x, HEIGHT + 2.0, false, SCREEN, text);
            m.dark = dark;
            if name == "open" {
                let branch = m.beside(3, SCREEN, text).map(|mut s| {
                    s.point(s.rect.x + 30.0, s.rect.y + 40.0);
                    s
                });
                m.set_branch(Some(3));
                sheet(&mut screen, text, &m, k);
                branch.iter().for_each(|b| sheet(&mut screen, text, b, k));
            } else {
                m.point(m.rect.x + 30.0, m.rect.y + 40.0);
                sheet(&mut screen, text, &m, k);
            }
        }
        let mut part = Canvas::new(screen.w, (260.0 * k) as i32);
        stamp(&mut part, &screen, 0, 0);
        save(&part, &format!("{out}/{tone}-menus-{name}.png"));
    }
}

fn windows(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let facts = Facts { battery: false, sound: true, net: Net { via: Via::Cable, internet: true } };
    let run = |w: &mut Window, seconds: f32| {
        (0..(seconds * 1000.0) as i32).for_each(|_| {
            w.step(0.001);
        })
    };
    for name in ["window", "menu", "sheet", "analog", "way", "low", "english"] {
        orchard::ui::set_russian(name != "english");
        let mut p = Prefs::default();
        p.signs.sound = false;
        let mut w = Window::new(p, facts, dark, if name == "low" { 340.0 } else { 760.0 }, text);
        let (width, height) = w.size();
        let (x, y) = (((SCREEN.0 - width) * 0.5).round(), 90.0);
        let mut menu = None;
        let click = |w: &mut Window, x: f32, y: f32| {
            w.press(x, y);
            w.release(Some((x, y)))
        };
        // The button for the options, and the one of the first choice.
        let (options, choice) = ((width - 90.0, 0.0), (width - 41.0, 71.0));
        match name {
            "menu" => {
                if let Some(Act::Open(m)) = click(&mut w, choice.0, choice.1) {
                    let rows = m.rows();
                    let now = rows.iter().position(|r| r.1 == m.now).unwrap();
                    let mut s = Menu::new(rows.into_iter().map(|(name, c)| Item::new(name, c).checked(c == m.now)).collect(), 0.0, 0.0, false, SCREEN, text);
                    s.dark = dark;
                    s.lay_over(now, x + m.right, y + m.middle);
                    s.point(x + m.right - 40.0, y + m.middle);
                    menu = Some(s);
                }
            }
            "low" => {
                w.wheel(-2.0);
                run(&mut w, 0.4);
            }
            "window" => {
                w.point(Some((25.0, 26.0)));
                run(&mut w, 0.1);
            }
            _ => {
                let at = (0..height as i32).find(|y| {
                    w.press(options.0, *y as f32);
                    w.release(Some((options.0, *y as f32)));
                    w.has_sheet()
                });
                assert!(at.is_some(), "the button opens the sheet");
                run(&mut w, if name == "way" { 0.05 } else { 0.6 });
                if name == "analog" {
                    // The second style, wherever it is on the sheet.
                    let hit = (0..height as i32).step_by(6).any(|y| click(&mut w, width * 0.5 + 130.0, y as f32).is_some() && w.prefs.clock.analog);
                    assert!(hit, "hands can be chosen");
                    w.prefs.clock = Clock { analog: true, hours24: Some(false), ..Clock::default() };
                    run(&mut w, 0.6);
                }
            }
        }
        let mut screen = Canvas { w: (SCREEN.0 * k) as i32, h: (SCREEN.1 * k) as i32, px: paper.to_vec() };
        let (pw, ph) = ((width * k).round() as i32, (height * k).round() as i32);
        let start = Instant::now();
        let mut base = Base::new(&w, behind, (x * k, y * k), k, text);
        let made = start.elapsed().as_secs_f64() * 1000.0;
        let mut c = Canvas::new(pw, ph);
        let start = Instant::now();
        w.paint(&mut c, text, &mut base, k);
        let first = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        for i in 0..20 {
            // As while a switch moves: something on the page or the sheet is another one every time.
            w.set_active(i % 2 == 0);
            w.paint(&mut c, text, &mut base, k);
        }
        println!("settings {pw}x{ph} {name}: {made:.1} + {first:.1} ms once, {:.2} ms a frame", start.elapsed().as_secs_f64() * 1000.0 / 20.0);
        w.set_active(true);
        w.paint(&mut c, text, &mut base, k);
        let (blur, down, strength) = orchard::ui::finder::SHADOW;
        screen.shadow(Rect::new(x, y, width, height).scale(k), RADIUS * k, blur * k, down * k, strength);
        stamp(&mut screen, &c, (x * k) as i32, (y * k) as i32);
        if let Some(m) = &menu {
            sheet(&mut screen, text, m, k);
        }
        // Only the part with the window, so that it can be looked at closely.
        let (cx, cy, cw, ch) = (((x - 50.0) * k) as i32, ((y - 50.0) * k) as i32, ((width + 100.0) * k) as i32, ((height + 110.0) * k) as i32);
        let mut part = Canvas::new(cw, ch);
        stamp(&mut part, &screen, -cx, -cy);
        save(&part, &format!("{out}/{tone}-settings-{name}.png"));
    }
    orchard::ui::set_russian(true);
}
