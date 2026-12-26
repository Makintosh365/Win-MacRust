//! Control Center: its sliders, tiles in all their sizes, the panels, the editor with its gallery, and the sign for the
//! keys of the volume.

use std::sync::Arc;
use std::time::Instant;

use orchard::gfx::bitmap::Bitmap;
use orchard::gfx::canvas::{Canvas, Rgba};
use orchard::gfx::glass::Backdrop;
use orchard::gfx::text::Text;
use orchard::ui::control::gallery::{Base, Gallery};
use orchard::ui::control::level::Level;
use orchard::ui::control::{Center, Device, Gadget, Kind, Layout, Link, Media, Network, Output, Panes, Placed, Size, Sort, State};
use orchard::ui::menu::{Item, Menu};
use orchard::ui::net::{Net, Via};
use orchard::ui::slider::{self, Colours, Grip};
use orchard::ui::time::Moment;

use super::{SCREEN, icon, save, sheet, stamp};

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], behind: &Backdrop, text: &mut Text, k: f32) {
    let dark = tone == "dark";
    sliders(out, tone);
    // The blue of the lesson that the measures are from, to hold them side by side.
    let blue: Vec<[u8; 4]> = (0..paper.len()).map(|i| (i as f32 / paper.len() as f32, i)).map(|(y, _)| [(214.0 + 20.0 * y) as u8, (88.0 + 14.0 * y) as u8, (24.0 + 6.0 * y) as u8, 255]).collect();
    for (name, paper) in [("blue", &blue[..]), ("paper", paper)] {
        let mut arranged = Scene::new(paper, dark, k);
        let mut c = arranged.center(state(dark), Layout::default(), text);
        c.set_editing(true);
        let gallery = arranged.gallery(&mut c, text, |_, _| {});
        arranged.show(&c, text);
        if name == "paper" {
            // The menu of the tile for sound, as on scene 108.
            let at = (SCREEN.0 - 200.0, 372.0);
            let rows = vec![Item::dead("Размер"), Item::new("Маленький", 0), Item::new("Средний", 0), Item::new("Большой", 0).checked(true), Item::separator(), Item::dead("В строке меню"), Item::new("Показывать", 0).checked(true), Item::new("Не показывать", 0), Item::separator(), Item::new("Удалить", 0)];
            let mut menu = Menu::new(rows, at.0, at.1, false, SCREEN, text);
            menu.dark = dark;
            menu.point(at.0 + 40.0, at.1 + 6.0 + 24.0 * 4.5 + 11.0 + 24.0);
            sheet(&mut arranged.screen, text, &menu, k);
        }
        save(&arranged.screen, &format!("{out}/{tone}-control-edit-{name}.png"));
        drop(gallery);
    }
    // One category while a tile is in the hand, and a search.
    let mut s = Scene::new(paper, dark, k);
    let mut c = s.center(state(dark), Layout::default(), text);
    c.set_editing(true);
    c.take_new(Placed { kind: Kind::Timer, size: Size::Small }, orchard::gfx::canvas::Rect::new(500.0, 300.0, 63.0, 63.0), (520.0, 330.0));
    c.point(SCREEN.0 - 210.0, 300.0, true);
    run(&mut c, 0.12);
    s.gallery(&mut c, text, |g, text| {
        (0..4).for_each(|_| {
            g.key(orchard::ui::spotlight::Key::Down, orchard::ui::spotlight::Held { ctrl: false, shift: false }, text);
        });
    });
    s.show(&c, text);
    let panes = Panes::with(behind, (0.0, 0.0), true);
    let r = c.hand().expect("a tile is in the hand");
    let mut hand = Canvas::new((r.w * k).ceil() as i32, (r.h * k).ceil() as i32);
    c.paint_hand(&mut hand, text, &panes, (r.x, r.y), k);
    stamp(&mut s.screen, &hand, (r.x * k) as i32, (r.y * k) as i32);
    save(&s.screen, &format!("{out}/{tone}-control-hand.png"));
    let mut s = Scene::new(paper, dark, k);
    let mut c = s.center(state(dark), sizes(), text);
    c.set_editing(true);
    s.gallery(&mut c, text, |g, text| g.insert("экран", text));
    s.show(&c, text);
    save(&s.screen, &format!("{out}/{tone}-control-search.png"));
    grids(out, tone, paper, dark, text, k);
    panels(out, tone, paper, dark, text, k);
}

fn state(dark: bool) -> State {
    let output = |name: &str, device| Output { name: name.into(), current: device == Device::Speakers, device, ..Output::default() };
    let net = |name: &str, known: bool, signal, link| Network { name: name.into(), profile: known.then(|| name.into()), signal, locked: name != "Кафе", link };
    let gadget = |name: &str, sort, link| Gadget { name: name.into(), sort, link, ..Gadget::default() };
    State {
        net: Net { via: Via::Wifi(2), internet: true },
        wifi: Some((true, "Домашняя сеть".into())),
        bluetooth: Some(true),
        share: Some("Мои устройства".into()),
        focus: Some(false),
        dark,
        stage: Some(false),
        sound: Some(0.72),
        display: Some(0.9),
        media: Some(Media { title: "Лунная соната".into(), artist: "Людвиг ван Бетховен".into(), playing: true, art: Some(Arc::new(cover())) }),
        outputs: vec![output("Динамики (Realtek Audio)", Device::Speakers), output("Наушники", Device::Headphones), output("XV322QK KV", Device::Screen)],
        mic: Some(true),
        night: Some(false),
        battery: Some((0.8, true)),
        networks: Some(vec![net("Домашняя сеть", true, 2, Link::On), net("Дача", true, 1, Link::Joining), net("Соседи снизу", false, 2, Link::Off), net("Кафе", false, 0, Link::Off)]),
        gadgets: Some(vec![gadget("Наушники WH-1000XM5", Sort::Headphones, Link::On), gadget("Клавиатура", Sort::Keyboard, Link::On), gadget("Мышь MX Master", Sort::Mouse, Link::Off), gadget("Геймпад", Sort::Gamepad, Link::Off), gadget("Телефон", Sort::Phone, Link::Off)]),
        now: Moment { weekday: 4, day: 24, month: 12, hour: 17, minute: 5, second: 42 },
        ..State::default()
    }
}

fn cover() -> Bitmap {
    icon(4)
}

/// Every tile that says something different in another size.
fn sizes() -> Layout {
    use Kind::*;
    use Size::*;
    let all = [
        (Sound, Wide), (Display, Wide), (Wifi, Small), (Bluetooth, Small), (Clock, Small), (Battery, Small), (Wifi, Square), (Media, Wide), (Clock, Wide), (Battery, Wide), (Dark, Wide), (Shot, Wide), (Desktop, Square), (Focus, Square),
        (Timer, Wide), (Lock, Wide), (Mic, Small), (Night, Small), (Record, Small), (Sleep, Small),
    ];
    let mut l = Layout(Vec::new());
    all.into_iter().for_each(|(kind, size)| l.add(Placed { kind, size }));
    l
}

fn run(c: &mut Center, seconds: f32) {
    (0..(seconds * 240.0) as usize).for_each(|_| {
        c.step(1.0 / 240.0);
    });
}

/// A desktop with Control Center on it.
struct Scene {
    screen: Canvas,
    panes: Option<Panes>,
    dark: bool,
    k: f32,
}

impl Scene {
    fn new(paper: &[[u8; 4]], dark: bool, k: f32) -> Scene {
        Scene { screen: Canvas { w: (SCREEN.0 * k) as i32, h: (SCREEN.1 * k) as i32, px: paper.to_vec() }, panes: None, dark, k }
    }

    fn shot(&self, x: i32, y: i32, w: i32, h: i32) -> Vec<[u8; 4]> {
        let at = |x: i32, y: i32| self.screen.px[(y.clamp(0, self.screen.h - 1) * self.screen.w + x.clamp(0, self.screen.w - 1)) as usize];
        (0..w * h).map(|i| at(x + i % w, y + i / w)).collect()
    }

    fn center(&mut self, s: State, layout: Layout, _text: &mut Text) -> Center {
        let mut c = Center::new(s, layout, SCREEN);
        run(&mut c, 1.0);
        let (r, k) = (c.reach(), self.k);
        let (w, h) = ((r.w * k).ceil() as i32, (r.h * k).ceil() as i32);
        let shot = self.shot((r.x * k) as i32, (r.y * k) as i32, w, h);
        self.panes = Some(Panes::new(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k), (r.x * k, r.y * k)));
        c
    }

    fn show(&mut self, c: &Center, text: &mut Text) {
        let (win, k, panes) = (c.window(), self.k, self.panes.as_ref().expect("a center"));
        let mut canvas = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        c.paint(&mut canvas, text, panes, k);
        let began = Instant::now();
        (0..20).for_each(|_| c.paint(&mut canvas, text, panes, k));
        println!("control center {}x{}: {:.2} ms a frame", canvas.w, canvas.h, began.elapsed().as_secs_f64() * 50.0);
        stamp(&mut self.screen, &canvas, (win.x * k) as i32, (win.y * k) as i32);
    }

    fn gallery(&mut self, c: &mut Center, text: &mut Text, act: impl Fn(&mut Gallery, &mut Text)) -> Gallery {
        let k = self.k;
        run(c, if c.is_carrying() { 0.0 } else { 1.0 });
        let grid = SCREEN.0 - 14.0 - orchard::ui::control::layout::span(4);
        let mut g = Gallery::new(c.state().clone(), c.layout().0.iter().map(|p| p.kind).collect(), self.dark, (0.0, SCREEN.0), grid, SCREEN.1 - 76.0, text);
        let win = g.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let shot = self.shot((win.x * k) as i32, (win.y * k) as i32, w, h);
        let began = Instant::now();
        let mut base = Base::new(&g, &Backdrop::new(w as usize, h as usize, &shot, 22.0 * k), k);
        let glass = began.elapsed();
        act(&mut g, text);
        (0..200).for_each(|_| {
            g.step(0.004);
        });
        let mut canvas = Canvas::new(w, h);
        let began = Instant::now();
        g.paint(&mut canvas, text, &mut base, k);
        let first = began.elapsed();
        let began = Instant::now();
        (0..20).for_each(|_| g.paint(&mut canvas, text, &mut base, k));
        println!("gallery {w}x{h}: glass {glass:.2?}, first {first:.2?}, then {:.2} ms a frame", began.elapsed().as_secs_f64() * 50.0);
        stamp(&mut self.screen, &canvas, (win.x * k) as i32, (win.y * k) as i32);
        g
    }

    /// The right part of the screen, where everything is.
    fn part(&self, wide: f32) -> Canvas {
        let w = (wide * self.k) as i32;
        Canvas { w, h: self.screen.h, px: self.shot(self.screen.w - w, 0, w, self.screen.h) }
    }
}

fn beside(all: Vec<Canvas>) -> Canvas {
    let mut c = Canvas::new(all.iter().map(|c| c.w).sum(), all.iter().map(|c| c.h).max().unwrap_or(1));
    let mut x = 0;
    for part in &all {
        stamp(&mut c, part, x, 0);
        x += part.w;
    }
    c
}

/// At rest, with a slider under the pointer, in the hand, and with other sizes.
fn grids(out: &str, tone: &str, paper: &[[u8; 4]], dark: bool, text: &mut Text, k: f32) {
    let mut all = Vec::new();
    for (n, layout) in [Layout::default(), Layout::default(), sizes(), sizes()].into_iter().enumerate() {
        let mut s = Scene::new(paper, dark, k);
        let mut c = s.center(state(dark), layout, text);
        let (x, y) = if n < 2 { (SCREEN.0 - 160.0, 26.0 + 7.0 + 76.0 * 4.0 + 41.5) } else { (SCREEN.0 - 14.0 - 291.0 + 70.0, 26.0 + 7.0 + 41.5) };
        if n > 0 {
            c.point(x, y, false);
        }
        if n == 1 || n == 2 {
            c.press(x, y);
        }
        if n == 3 {
            c.set_clock(Moment { hour: 9, minute: 40, ..Moment::default() }, Some(272.0));
        }
        run(&mut c, 0.5);
        s.show(&c, text);
        all.push(s.part(340.0));
    }
    save(&beside(all), &format!("{out}/{tone}-control-grids.png"));
}

/// All panels, one of them half way, and the sign for the volume.
fn panels(out: &str, tone: &str, paper: &[[u8; 4]], dark: bool, text: &mut Text, k: f32) {
    let mut all = Vec::new();
    for (kind, seconds) in [(Kind::Sound, 1.5), (Kind::Wifi, 0.07), (Kind::Wifi, 1.5), (Kind::Bluetooth, 1.5), (Kind::Display, 1.5), (Kind::Timer, 1.5)] {
        let mut s = Scene::new(paper, dark, k);
        let mut c = s.center(state(dark), if kind == Kind::Timer { sizes() } else { Layout::default() }, text);
        // Use the actual hit rectangle. Searching by simulated clicks used to rebuild the
        // entire desktop and its blurred backdrop thousands of times for one picture.
        let tile = c.tile_rect(kind).expect("a visible tile");
        let (x, y) = (tile.right() - 13.0, tile.y + 12.0);
        c.press(x, y);
        c.release(x, y);
        assert_eq!(c.open_panel(), Some(kind));
        run(&mut c, seconds);
        c.point(SCREEN.0 - 100.0, 26.0 + 6.0 + 86.0 + 33.0, false);
        run(&mut c, 0.01);
        s.show(&c, text);
        all.push(s.part(340.0));
    }
    save(&beside(all), &format!("{out}/{tone}-control-panels.png"));
    let mut all = Vec::new();
    for (kind, title, level) in [(Kind::Sound, "Динамики (Realtek Audio)", 0.44), (Kind::Display, "Экран", 0.54), (Kind::Sound, "Наушники", 0.0)] {
        let mut s = Scene::new(paper, dark, k);
        let mut l = Level::new(kind, title.into(), level, SCREEN.0);
        (0..200).for_each(|_| {
            l.step(0.004);
        });
        let win = l.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let shot = s.shot((win.x * k) as i32, (win.y * k) as i32, w, h);
        let mut c = Canvas::new(w, h);
        l.paint(&mut c, text, &Panes::new(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k), (win.x * k, win.y * k)), k);
        stamp(&mut s.screen, &c, (win.x * k) as i32, (win.y * k) as i32);
        let mut part = s.part(340.0);
        part.h = (110.0 * k) as i32;
        part.px.truncate((part.w * part.h) as usize);
        all.push(part);
    }
    save(&beside(all), &format!("{out}/{tone}-control-level.png"));
}

/// The slider of a window as on scenes 218 to 223, six times enlarged: at rest, on its way to glass, held, and at the ends.
fn sliders(out: &str, tone: &str) {
    let dark = tone == "dark";
    let ground = if dark { [40, 38, 38, 255] } else { [255; 4] };
    let colours = Colours { groove: if dark { Rgba::WHITE.alpha(0.18) } else { Rgba::hex(0xdedede) }, fill: Rgba::hex(0x006aff) };
    let all = [(0.5, 0.0), (0.5, 0.03), (0.5, 0.07), (0.5, 0.3), (0.0, 0.3), (0.04, 0.3), (1.0, 0.3), (1.0, 0.0)];
    let (w, h) = (120, 64);
    let mut big = Canvas::new(w * 6 * 2, h * 6 * 4);
    for (n, (value, held)) in all.into_iter().enumerate() {
        let mut c = Canvas::new(w, h);
        c.px.fill(ground);
        let mut g = Grip::default();
        (0..(held * 1000.0) as usize).for_each(|_| {
            g.step(true, 0.001);
        });
        slider::paint(&mut c, &slider::WINDOW, (14.0, 106.0), 30.0, value, g, 1.0, colours, 2.0);
        let (ox, oy) = ((n % 2) as i32 * w * 6, (n / 2) as i32 * h * 6);
        for y in 0..h * 6 {
            for x in 0..w * 6 {
                let at = ((y / 6 * w) + x / 6) as usize;
                big.px[((oy + y) * big.w + ox + x) as usize] = c.px[at];
            }
        }
    }
    save(&big, &format!("{out}/{tone}-slider.png"));
}
