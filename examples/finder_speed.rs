//! How long the finder takes to draw a frame, in a window of an ordinary size and in one that fills a 4K display:
//! `cargo run --profile quick --example finder_speed`
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::Bitmap;
use orchard::gfx::canvas::Canvas;
use orchard::gfx::glass::{Backdrop, Pane};
use orchard::gfx::text::Text;
use orchard::ui::finder::{Act, Finder, List, Mods, Mouse, Prefs, Shade, Surface, View, entry::{Entry, Icon, Stamp}, glass};

fn files(folder: &Path) -> List {
    let entry = |i: usize| Entry {
        path: folder.join(format!("Документ номер {i} с довольно длинным названием.txt")),
        name: String::new(),
        label: format!("Документ номер {i} с довольно длинным названием.txt"),
        folder: i.is_multiple_of(4),
        hidden: false,
        size: i as u64 * 7919,
        created: i as u64,
        changed: i as u64,
        stamp: Stamp { year: 2026, month: 12, day: 1 + (i % 24) as u8, hour: 12, minute: (i % 60) as u8 },
        kind: "Текстовый документ".into(),
        icon: if i.is_multiple_of(4) { Icon::Folder(None) } else { Icon::Own(format!("{i}").into()) },
    };
    List::Ready(Arc::new((0..3000).map(entry).map(Arc::new).collect()))
}

/// Measure the real overview render path on a fixed set of volumes, with
/// no OS I/O. Run with the "--computer" argument after Cargo's "--".
fn computer_speed(text: &mut Text) {
    use orchard::ui::finder::{COMPUTER, Drive, DriveKind, Place, Space};
    for (size, k) in [((920.0, 560.0), 2.0), ((2560.0, 1340.0), 1.5)] {
        let mut f = Finder::new(Path::new(COMPUTER), Prefs { size, ..Prefs::default() });
        f.set_places(vec![Place::computer()]);
        let drives: Arc<[Drive]> = ('A'..='Z').enumerate().map(|(i, letter)| {
            Drive::new(letter, DriveKind::Local, "Рабочий диск", "NTFS", Space::measured((1 + i as u64) << 30, 32 << 30))
        }).collect();
        f.set_drives(drives.clone());
        let (w, h) = ((size.0 * k) as i32, (size.1 * k) as i32);
        let mut px = vec![[0u8; 4]; (w * h) as usize];
        let pane = Pane::new(glass(false), &Backdrop::flat([200, 120, 60]));
        let mut paint = |f: &mut Finder| {
            let at = Instant::now();
            let rect = f.paint(&mut Surface::new(&mut px, w, h), text, &pane, (0.0, 0.0), k);
            (rect, at.elapsed().as_secs_f64() * 1000.0)
        };
        paint(&mut f);
        for _ in 0..120 {
            f.set_drives(drives.clone());
            assert!(!f.step(1.0 / 144.0));
            assert!(paint(&mut f).0.is_none(), "unchanged drives must not cause a repaint");
        }
        let mut hover: Vec<_> = (0..120).map(|i| {
            f.pointer_moved(if i % 2 == 0 { 250.0 } else { 190.0 }, 135.0);
            let (dirty, ms) = paint(&mut f);
            let (x0, y0, x1, y1) = dirty.expect("hover must repaint one drive");
            assert!((x1 - x0) * (y1 - y0) < w * h / 4);
            ms
        }).collect();
        let mut full: Vec<_> = (0..30).map(|_| { f.refresh(); paint(&mut f).1 }).collect();
        hover.sort_by(f64::total_cmp);
        full.sort_by(f64::total_cmp);
        println!("Мой компьютер, {w} × {h}, 26 дисков, наведение {:.3} мс, p90 {:.3} мс, всё окно {:.2} мс, в покое 0 перерисовок", hover[60], hover[108], full[15]);
    }
}

fn main() {
    let mut text = Text::new();
    if std::env::args().skip(1).any(|s| s == "--computer") {
        return computer_speed(&mut text);
    }
    for (name, size, k) in [("обычное окно, 4K при 200 %", (920.0, 560.0), 2.0), ("весь экран 4K при 200 %", (1920.0, 1000.0), 2.0), ("весь экран 4K при 150 %", (2560.0, 1340.0), 1.5)] {
        println!("{name}");
        for view in [View::Columns, View::List, View::Icons, View::Gallery] {
            let mut f = Finder::new(Path::new("C:\\Папка"), Prefs { view, size, ..Prefs::default() });
            let (w, h) = ((size.0 * k) as i32, (size.1 * k) as i32);
            let mut px = vec![[0u8; 4]; (w * h) as usize];
            let pane = Pane::new(glass(false), &Backdrop::flat([200, 120, 60]));
            let picture = Arc::new(Bitmap::new(256, 256, vec![[90, 90, 90, 255]; 65536]));
            let mut frame = |f: &mut Finder| {
                for a in f.take_acts() {
                    match a {
                        Act::Watch(all) => all.iter().for_each(|p| f.listed(p, files(p))),
                        Act::Icons(all) => all.into_iter().for_each(|i| f.picture(i, picture.clone())),
                        _ => {}
                    }
                }
                f.step(1.0 / 144.0);
                let t = Instant::now();
                let area = f.paint(&mut Surface::new(&mut px, w, h), &mut text, &pane, (0.0, 0.0), k);
                area.map(|_| t.elapsed().as_secs_f64() * 1000.0)
            };
            (0..6).for_each(|_| {
                frame(&mut f);
            });
            if view == View::Columns {
                let m = Mouse { x: 260.0, y: 65.0, clicks: 1, mods: Mods::default() };
                f.press(m);
                f.release(m);
                (0..60).for_each(|_| {
                    frame(&mut f);
                });
            }
            // The middle of a wide window is outside both columns. Turn the wheel over the second one.
            let x = if view == View::Columns { 480.0 } else { size.0 * 0.5 };
            // The wheel turns all the time: new rows with every frame.
            let mut times: Vec<f64> = (0..120)
                .map(|_| {
                    f.wheel(x, size.1 * 0.5, 0.0, 0.35);
                    frame(&mut f).expect("the wheel must actually scroll the view")
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let whole: f64 = (0..10).map(|_| { f.refresh(); frame(&mut f).expect("a full repaint") }).sum::<f64>() / 10.0;
            println!("  {view:?}: прокрутка {:.2} мс, p90 {:.2} мс, худший кадр {:.2} мс, всё окно заново {whole:.2} мс", times[60], times[108], times[119]);
        }
        let shade = Shade::new(k, true);
        let mut c = Canvas::new((size.0 * k) as i32 + 2 * shade.margin, (size.1 * k) as i32 + 2 * shade.margin);
        let t = Instant::now();
        let (w, h) = (c.w, c.h);
        (0..10).for_each(|_| shade.paint(&mut Surface::new(&mut c.px, w, h)));
        println!("  тень {:.2} мс", t.elapsed().as_secs_f64() * 100.0);
        let mut last = (w, h);
        let t = Instant::now();
        for i in 0..100 {
            let width = w - (i + 1) % 2 * 4;
            shade.repaint(&mut Surface { px: &mut c.px, w: width, h, stride: w }, Some(last));
            last = (width, h);
        }
        println!("  край тени при изменении ширины {:.3} мс", t.elapsed().as_secs_f64() * 10.0);
    }
}
