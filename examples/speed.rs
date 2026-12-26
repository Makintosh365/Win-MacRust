//! How long the parts of a frame take: `cargo run --profile quick --example speed`
use orchard::gfx::{bitmap::Bitmap, canvas::*, glass::*, text::Text};
use orchard::ui::{find::Name, spotlight::*};
use std::sync::Arc;
use std::time::Instant;

fn time(name: &str, mut f: impl FnMut()) {
    let t = Instant::now();
    (0..100).for_each(|_| f());
    println!("{name:<10} {:.2} ms", t.elapsed().as_secs_f64() * 10.0);
}

fn main() {
    let mut c = Canvas::new(1884, 372);
    let back = Backdrop::flat([90, 120, 200]);
    let mut glass = Glass::dock(false);
    let lit = Pane::new(glass, &back);
    glass.shadow = 0.0;
    let unlit = Pane::new(glass, &back);
    let icon = Bitmap::new(256, 256, vec![[90, 90, 90, 255]; 65536]);
    let r = Rect::new(120.0, 222.0, 1640.0, 138.0);
    time("clear", || c.clear());
    time("shadow", || c.shadow(r, 42.0, 32.0, 10.0, 0.2));
    time("plate+sh", || plate(&mut c, r, 42.0, &lit, (0.0, 0.0), 2.0));
    time("plate", || plate(&mut c, r, 42.0, &unlit, (0.0, 0.0), 2.0));
    time("12 icons", || (0..12).for_each(|i| c.image(Rect::new(130.5 + i as f32 * 120.0, 100.3, 140.0, 140.0), &icon, 1.0, 0.0)));
    time("clicks", || c.catch_clicks(r));
    spotlight(1.5);
}

/// Spotlight on a display of `k` pixels per point: getting ready, at rest, and every frame while it opens at its best.
fn spotlight(k: f32) {
    let icon = Arc::new(Bitmap::new(105, 105, vec![[90, 90, 90, 255]; 105 * 105]));
    let groups = [Group::Internet, Group::Work, Group::Creative, Group::Other];
    let app = |i: usize| {
        let name = format!("Программа {i}");
        App { id: name.clone(), target: name.clone(), key: Name::new(&name), name, icon: Some(icon.clone()), group: groups[i % 4], used: 9usize.saturating_sub(i) as f32 }
    };
    let library = Arc::new(Library { apps: (0..150).map(app).collect(), ..Library::default() });
    let mut text = Text::new();
    let mut open = || {
        let mut s = Spotlight::new(View::All, library.clone(), (2560.0, 1440.0), 1360.0, 0);
        // Over the field, so that the buttons come out.
        (0..2).for_each(|i| s.point(1200.0 + i as f32 * 4.0, 400.0, false, &mut text));
        (0..400).for_each(|_| {
            s.step(1.0 / 240.0);
        });
        s
    };
    let win = open().window();
    let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
    println!("spotlight  {w}x{h}");
    let shot: Vec<[u8; 4]> = (0..w * h).map(|i| [(i % w / 8) as u8, (i / w / 8) as u8, 90, 255]).collect();
    let behind = || Backdrop::new(w as usize, h as usize, &shot, BLUR * k);
    time("  backdrop", || {
        behind();
    });
    let back = behind();
    time("  panes", || drop(Panes::new(&back, false, w, h)));
    let (panes, mut c) = (Panes::new(&back, false, w, h), Canvas::new(w, h));
    let mut other = Text::new();
    for programs in [true, false] {
        let act = |s: &mut Spotlight| if programs { s.set_view(View::Apps) } else { s.insert("про") };
        let name = if programs { "  programs" } else { "  results" };
        let mut best = [f64::MAX; 40];
        for _ in 0..40 {
            let mut s = open();
            act(&mut s);
            for b in &mut best {
                s.step(1.0 / 144.0);
                let t = Instant::now();
                s.paint(&mut c, &mut other, &panes, k);
                *b = b.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            (0..400).for_each(|_| {
                s.step(1.0 / 240.0);
            });
            s.paint(&mut c, &mut other, &panes, k);
        }
        let frames: Vec<String> = best.iter().map(|b| format!("{b:.1}")).collect();
        println!("{name}: {} ms", frames.join(" "));
        let mut s = open();
        act(&mut s);
        (0..400).for_each(|_| {
            s.step(1.0 / 240.0);
        });
        time("  at rest", || s.paint(&mut c, &mut other, &panes, k));
        // Compare forced repaints above with what is actually redrawn on a
        // blink, 530 ms apart, while the result list and selection stand still.
        time("  blink", || {
            s.waited(0.529);
            assert!(s.step(0.001));
            let changed = s.paint_update(&mut c, &mut other, &panes, k);
            assert!(changed > 0 && changed < h / 4);
        });
    }
}
