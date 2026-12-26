//! The actions of Spotlight for `preview`: two letters, the sentence they become, and the notes in the corner.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::app_tile;
use orchard::gfx::canvas::Canvas;
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::banner::{self, Card};
use orchard::ui::deeds::tiles::Face;
use orchard::ui::deeds::{Deed, State};
use orchard::ui::dock::{Dock, Grip, Kind, Panes, Tile};
use orchard::ui::stack::{Load, pile};
use orchard::ui::spotlight::{self, Clip, Key, Library, Spotlight, View};

use super::{SCREEN, icon, list, save, stamp};

type Act<'a> = &'a dyn Fn(&mut Spotlight, &mut dyn FnMut(&mut Spotlight, f32));

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], mut library: Library, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    library.places = ["Рабочий стол", "Документы", "Загрузки", "Изображения"].map(|n| (n.to_string(), PathBuf::from(n))).into();
    let library = Arc::new(library);
    let state = State { loud: Some(true), dark, quiet: Some(false), now: 18 * 3600 + 30 * 60 };
    let clip = |id, text: &str, note: &str, files| Clip { id, text: text.into(), note: note.into(), files };
    let clips = Arc::new(vec![clip(3, "Невский проспект, дом 1", "Текст • 23 знака", false), clip(2, "Отчёт за год.xlsx, Смета.docx", "2 файла • D:\\Работа", true), clip(1, "https://example.com/very/long/address", "Текст • 37 знаков", false)]);
    let write = |s: &mut Spotlight, what: &str| s.insert(what);
    let key = |s: &mut Spotlight, k: Key| s.key(k, Default::default());
    let all: [(&str, Act); 16] = [
        ("buttons", &|s, run| {
            let mut t = Text::new();
            (0..2).for_each(|i| s.point(500.0 + i as f32 * 4.0, 160.0, false, &mut t));
            run(s, 1.0);
        }),
        ("letters", &|s, run| {
            write(s, "дн");
            run(s, 1.0);
        }),
        ("name", &|s, run| {
            write(s, "Написать");
            run(s, 1.0);
        }),
        ("turn", &|s, run| {
            write(s, "дн");
            run(s, 1.0);
            key(s, Key::Enter);
            run(s, 0.16);
        }),
        ("mail", &|s, run| {
            write(s, "нп");
            key(s, Key::Enter);
            run(s, 0.6);
        }),
        ("mail-text", &|s, run| {
            write(s, "нп");
            key(s, Key::Enter);
            write(s, "Мы можем обс");
            run(s, 0.6);
        }),
        ("mail-lines", &|s, run| {
            write(s, "нп");
            key(s, Key::Enter);
            write(s, "Мы можем обсудить идеи авторов?");
            key(s, Key::Tab);
            write(s, "anna@example.com");
            key(s, Key::Tab);
            write(s, "Журнал");
            run(s, 1.05);
        }),
        ("reminder", &|s, run| {
            write(s, "дн");
            key(s, Key::Enter);
            run(s, 0.5);
            write(s, "Растяжка");
            run(s, 1.05);
        }),
        ("reminder-when", &|s, run| {
            write(s, "дн");
            key(s, Key::Enter);
            run(s, 0.5);
            write(s, "Растяжка");
            key(s, Key::Tab);
            run(s, 1.05);
        }),
        ("folder", &|s, run| {
            write(s, "сп");
            key(s, Key::Enter);
            write(s, "Отпуск");
            key(s, Key::Tab);
            write(s, "до");
            run(s, 1.05);
        }),
        ("sound", &|s, run| {
            write(s, "вз");
            run(s, 0.8);
            key(s, Key::Enter);
            run(s, 0.2);
        }),
        ("timer", &|s, run| {
            write(s, "таймер");
            key(s, Key::Tab);
            run(s, 1.05);
        }),
        ("actions", &|s, run| {
            s.set_view(View::Actions);
            run(s, 1.5);
        }),
        ("actions-more", &|s, run| {
            s.set_view(View::Actions);
            run(s, 0.5);
            (0..14).for_each(|_| key(s, Key::Down));
            run(s, 1.5);
        }),
        ("line", &|s, run| {
            write(s, "> ipconfig /all");
            run(s, 1.0);
        }),
        ("clips", &|s, run| {
            s.set_view(View::Clips);
            run(s, 1.5);
        }),
    ];
    let mut sheet = Canvas::new(1500, 0);
    for (name, act) in all {
        let mut s = Spotlight::new(View::All, library.clone(), SCREEN, SCREEN.1 - 80.0, 0);
        s.equip(true, Some(clips.clone()), state);
        let win = s.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let (ox, oy) = ((win.x * k) as i32, (win.y * k) as i32);
        let wide = (SCREEN.0 * k) as i32;
        let shot: Vec<[u8; 4]> = (0..w * h).map(|i| paper[((i / w + oy) * wide + i % w + ox) as usize]).collect();
        let panes = spotlight::Panes::new(&Backdrop::new(w as usize, h as usize, &shot, spotlight::BLUR * k), dark, w, h);
        let mut own = Text::new();
        let mut run = |s: &mut Spotlight, seconds: f32| (0..(seconds * 240.0).round() as i32).for_each(|_| {
            s.arrange(&mut own);
            s.step(1.0 / 240.0);
        });
        act(&mut s, &mut run);
        s.arrange(text);
        let mut c = Canvas::new(w, h);
        s.paint(&mut c, text, &panes, k);
        let t = Instant::now();
        (0..20).for_each(|_| s.paint(&mut c, text, &panes, k));
        println!("{name}: {:.2} ms a frame", t.elapsed().as_secs_f64() * 50.0);
        let mut part = Canvas { w, h, px: shot };
        stamp(&mut part, &c, 0, 0);
        // Only as much of it as there is anything on, one below the other.
        let rows = (0..h).rev().find(|y| c.row(*y).iter().any(|p| p[3] > 40)).unwrap_or(0) + 20;
        sheet.px.extend((0..rows.min(h)).flat_map(|y| (0..1500).map(|x| part.px.get((y * w + x) as usize).filter(|_| x < w).copied().unwrap_or([255; 4])).collect::<Vec<_>>()));
        sheet.h += rows.min(h);
        if ["mail-lines", "reminder-when", "actions", "clips"].contains(&name) {
            save(&sheet, &format!("{out}/{tone}-deeds-{name}.png"));
            sheet = Canvas::new(1500, 0);
        }
    }
    notes(out, tone, paper, text, k);
    folders(out, tone, paper, text, k);
}

fn notes(out: &str, tone: &str, paper: &[[u8; 4]], text: &mut Text, k: f32) {
    let wide = (SCREEN.0 * k) as i32;
    let mut screen = Canvas { w: wide, h: (SCREEN.1 * k) as i32, px: paper.to_vec() };
    let mut top = 40.0;
    for (face, title, words) in [
        (Face::Deed(Deed::Timer, false), "Таймер", "Время вышло: 10 мин"),
        (Face::Deed(Deed::Reminder, false), "Напоминание", "Полить цветы и проверить, закрыто ли окно на кухне, потому что ночью обещали дождь"),
        (Face::Deed(Deed::Note, false), "Заметка сохранена", "C:\\Users\\Анна\\Documents\\Купить молоко и хлеб.txt"),
    ] {
        let mut card = Card::new(face, title.into(), words, true, tone == "dark", SCREEN.0, top, text);
        (0..60).for_each(|_| {
            card.step(0.02);
        });
        if title == "Напоминание" {
            card.point((SCREEN.0 - 100.0, top + 20.0));
        }
        let win = card.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let (ox, oy) = ((win.x * k) as i32, (win.y * k) as i32);
        let shot: Vec<[u8; 4]> = (0..w * h).map(|i| screen.px[((i / w + oy) * wide + (i % w + ox).min(wide - 1)) as usize]).collect();
        let pane = card.pane(&Backdrop::new(w as usize, h as usize, &shot, banner::BLUR * k));
        let mut c = Canvas::new(w, h);
        card.paint(&mut c, text, &pane, k);
        stamp(&mut screen, &c, ox, oy);
        top = card.below();
    }
    let (x, h) = (wide - 860, 620);
    let part = Canvas { w: 860, h, px: (0..h).flat_map(|y| screen.px[(y * wide + x) as usize..((y + 1) * wide) as usize].to_vec()).collect() };
    save(&part, &format!("{out}/{tone}-deeds-notes.png"));
}

/// Something on its way into a folder in the Dock: without a share, with one, and as it arrives.
fn folders(out: &str, tone: &str, paper: &[[u8; 4]], text: &mut Text, k: f32) {
    let dark = tone == "dark";
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let panes = Panes::new(&Backdrop::new(w as usize, h as usize, paper, 11.0 * k), dark);
    let sheet = |n: usize| Arc::new(icon(n));
    let piles = [Arc::new(pile(&[sheet(3), sheet(4)])), Arc::new(pile(&[sheet(5), sheet(3), sheet(4)]))];
    let tile = |key: &str, icon, grip| Tile { key: key.into(), name: key.into(), kind: if key == "|" { Kind::Separator } else { Kind::App }, icon: Some(icon), running: key == "а", count: 0, grip };
    let row = |pile: usize| vec![tile("а", Arc::new(app_tile(&icon(0), dark)), Grip::Fixed), tile("|", sheet(0), Grip::Fixed), tile("Загрузки", Arc::new(list::icon()), Grip::Shelf), tile("Стопка", piles[pile].clone(), Grip::Shelf), tile("б", Arc::new(app_tile(&icon(8), dark)), Grip::Fixed)];
    let mut sheet = Canvas::new(760, 0);
    for (load, seconds) in [(Load { share: None, beat: 4 }, None), (Load { share: None, beat: 9 }, Some(0.06)), (Load { share: Some(0.14), beat: 0 }, Some(0.11)), (Load { share: Some(0.7), beat: 0 }, Some(1.0))] {
        let mut dock = Dock::new(56.0, 104.0, SCREEN);
        dock.dark = dark;
        dock.set_tiles(row(0));
        dock.step(1.0, None);
        dock.set_load("Загрузки", Some(load));
        if let Some(t) = seconds {
            dock.set_tiles(row(1));
            dock.step(t, None);
        }
        let win = dock.window();
        let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        dock.paint(&mut c, text, &panes, k);
        let mut screen = Canvas { w, h, px: paper.to_vec() };
        stamp(&mut screen, &c, (win.x * k) as i32, (win.y * k) as i32);
        let (x, y) = ((w - 760) / 2, h - 180);
        sheet.px.extend((y..h).flat_map(|y| screen.px[(y * w + x) as usize..(y * w + x + 760) as usize].to_vec()));
        sheet.h += 180;
    }
    save(&sheet, &format!("{out}/{tone}-deeds-folders.png"));
}
