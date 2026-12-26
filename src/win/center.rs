//! Control Center while its tiles are arranged: the gallery with its window, the tile in the hand, the menu of a tile, and
//! the file in which the arrangement is kept. Also what a click on a tile leads to.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F4, VK_INSERT, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
use windows::core::w;

use super::popup::Popup;
use super::window::{self, Input, Layer, Mods};
use super::{Desk, actions, config, controls, drag, held, network_page, spotlight};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::Backdrop;
use crate::ui::control::gallery::{Base, Do, Gallery};
use crate::ui::control::{Kind, Layout, Panes, Placed, Size, State};
use crate::ui::deeds::Task;
use crate::ui::menu::Item;
use crate::ui::net::Via;
use crate::ui::spotlight::{Held, Key, View};
use crate::ui::t;

/// How far the glass of the tiles and of the gallery blurs what is behind it, in points.
pub const BLUR: f32 = 14.0;
const GALLERY_BLUR: f32 = 22.0;
/// How often the gallery asks for the keyboard: Windows can need a moment before it hands that over.
const PATIENCE: u8 = 30;
/// When it is looked at again what lies behind, in seconds after Windows has got other colours: every program follows in
/// its own time.
const LOOKS: [f32; 5] = [0.0, 0.25, 0.6, 1.2, 2.2];

/// What the menu of a tile changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Size(Kind, Size),
    /// Whether the sign that belongs to the tile is in the menu bar.
    Sign(Kind, bool),
    Remove(Kind),
}

pub struct Host {
    layout: Layout,
    gallery: Option<Open>,
    /// The window of the gallery that was there last: going there and back is no reason to close anything.
    last: isize,
    menu: Option<Popup<Change>>,
    hand: Option<Hand>,
    /// What was on the screen under Control Center when it opened: its pixels and how many are in a row.
    shot: (Vec<[u8; 4]>, i32),
    /// The list that is looked for.
    near: Option<Kind>,
    /// Escape has ended the arranging and is still held down: that is not for Control Center too.
    escape: bool,
    anew: Option<Anew>,
    /// Takes a picture of a part of the screen. Tests have something else here.
    see: See,
}

type See = fn(i32, i32, i32, i32) -> Vec<[u8; 4]>;

/// Control Center and the gallery get other glass while they are open.
struct Anew {
    age: f32,
    /// How often it was looked behind them, and the answer that has not come yet.
    looks: usize,
    wait: Option<Receiver<Vec<Shot>>>,
}

/// Where something is on the desktop, in pixels: its corner and its size.
type Place = (i32, i32, i32, i32);

/// A part of the screen without what Orchard has in front of it.
struct Shot {
    at: Place,
    px: Vec<[u8; 4]>,
    behind: Backdrop,
}

/// Looks behind windows of Orchard, on a thread of its own. They stay on the screen meanwhile, but are not on its picture.
fn look_behind(windows: Vec<isize>, places: Vec<(Place, f32)>, see: See) -> Receiver<Vec<Shot>> {
    let (send, seen) = channel();
    std::thread::spawn(move || {
        let leave_out = |on: bool| windows.iter().fold(true, |all, w| all & unsafe { SetWindowDisplayAffinity(HWND(*w as *mut _), if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }.is_ok());
        // Where Windows cannot do that they would be in their own glass.
        let alone = leave_out(true);
        let _ = unsafe { DwmFlush().and_then(|_| DwmFlush()) };
        let shot = |(at, blur): (Place, f32)| {
            let px = see(at.0, at.1, at.2, at.3);
            Shot { at, behind: Backdrop::new(at.2 as usize, at.3 as usize, &px, blur), px }
        };
        let shots = places.into_iter().filter(|_| alone).map(shot).collect();
        leave_out(false);
        let _ = send.send(shots);
    });
    seen
}

struct Open {
    ui: Gallery,
    layer: Layer,
    base: Base,
    /// What its glass was made for.
    behind: Backdrop,
    canvas: Canvas,
    /// The window that had the keyboard before.
    before: HWND,
    focused: bool,
    asks: u8,
}

/// The tile in the hand has a window of its own: it goes from the gallery to the grid.
struct Hand {
    layer: Layer,
    canvas: Canvas,
    panes: Panes,
}

impl Open {
    /// Lets the window before have the keyboard again, unless something else has it by now.
    fn give_back(&self) {
        unsafe {
            if GetForegroundWindow() == self.layer.hwnd && IsWindow(Some(self.before)).as_bool() {
                let _ = SetForegroundWindow(self.before);
            }
        }
    }
}

impl Host {
    pub fn new() -> Host {
        let file = config::folder().join("tiles.txt");
        let layout = std::fs::read(&file).ok().and_then(|b| Layout::parse(&String::from_utf8_lossy(&b))).unwrap_or_default();
        Host { layout, gallery: None, last: 0, menu: None, hand: None, shot: (Vec::new(), 0), near: None, escape: false, anew: None, see: window::capture }
    }

    pub fn layout(&self) -> Layout {
        self.layout.clone()
    }

    /// Keeps the picture of the screen under Control Center: it may need a larger one.
    pub fn keep(&mut self, shot: Vec<[u8; 4]>, wide: i32) {
        self.shot = (shot, wide);
    }

    pub fn owns(&self, window: isize) -> bool {
        self.gallery.as_ref().is_some_and(|g| g.layer.id() == window)
    }

    pub fn has_menu(&self) -> bool {
        self.menu.is_some()
    }

    pub fn has_keys(&self) -> bool {
        self.gallery.as_ref().is_some_and(|g| !g.ui.is_closing() && unsafe { GetForegroundWindow() } == g.layer.hwnd)
    }

    /// Whether another window is in front only because the gallery is there now, or is not any more.
    pub fn explains(&self, before: isize, now: isize) -> bool {
        self.last != 0 && (before == self.last || now == self.last)
    }

    /// Whether a click at a point is meant for something that belongs to the arranging.
    pub fn covers(&self, at: (f32, f32)) -> bool {
        self.menu.is_some() || self.gallery.as_ref().is_some_and(|g| !g.ui.is_closing() && g.ui.contains(at.0, at.1))
    }

    /// Whether Escape, held down now, is not for Control Center.
    pub fn keeps_escape(&mut self) -> bool {
        let arranging = self.menu.is_some() || self.gallery.as_ref().is_some_and(|g| !g.ui.is_closing());
        self.escape = arranging || self.escape && held(VK_ESCAPE);
        self.escape
    }

    /// Takes everything off the screen at once. Returns whether there was anything.
    pub fn drop_now(&mut self) -> bool {
        self.hand = None;
        let gallery = self.gallery.take();
        gallery.iter().for_each(Open::give_back);
        self.menu.take().is_some() | gallery.is_some()
    }

    fn save(&mut self, new: &Layout, pen: &config::Pen) {
        if self.layout != *new {
            self.layout = new.clone();
            pen.tiles(new.text());
        }
    }
}

impl Desk {
    /// Shows the gallery next to Control Center and lets its tiles be arranged.
    pub(super) fn edit_tiles(&mut self) {
        let (k, (left, _, right, floor)) = (self.k, self.free());
        let Some(all) = self.center.as_ref().map(|c| c.center.reach()) else { return };
        let (x, y) = self.corner(all);
        let Some(c) = &mut self.center else { return };
        // Below the last tile there are free places now, and what lies behind those was not in the first picture.
        let (w, h) = ((all.w * k).ceil() as i32, (all.h * k).ceil() as i32);
        let (mut shot, wide) = std::mem::take(&mut self.editor.shot);
        if wide == w {
            let rows = shot.len() as i32 / w;
            if h > rows {
                shot.extend(window::capture(x, y + rows, w, h - rows));
            }
            shot.truncate((w * h) as usize);
            c.panes = Panes::with(&Backdrop::new(w as usize, h as usize, &shot, BLUR * k), (all.x * k, all.y * k), c.panes.is_white());
        }
        c.center.set_editing(true);
        let placed = c.center.layout().0.iter().map(|p| p.kind).collect();
        let grid = c.center.left();
        let ui = Gallery::new(c.center.state().clone(), placed, self.snapshot.dark, (left, right), grid, floor, &mut self.text);
        let win = ui.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let white = c.panes.is_white();
        let (x, y) = self.corner(win);
        let shot = window::capture(x, y, w, h);
        let behind = Backdrop::new(w as usize, h as usize, &shot, GALLERY_BLUR * k);
        let base = Base::new(&ui, &behind, k);
        let before = unsafe { GetForegroundWindow() };
        let Ok(mut layer) = Layer::with_keyboard(w!("Orchard Gallery")) else { return };
        layer.set_alpha(0);
        self.editor.last = layer.id();
        self.editor.gallery = Some(Open { ui, layer, base, behind, canvas: Canvas::new(w, h), before, focused: false, asks: 0 });
        // For the tile in the hand, which can be anywhere: made now, not when it is taken.
        if let Ok(layer) = Layer::new(w!("Orchard Tile")) {
            layer.let_clicks_through();
            self.editor.hand = Some(Hand { layer, canvas: Canvas::new(1, 1), panes: Panes::with(&self.backdrop, (0.0, 0.0), white) });
        }
    }

    /// Ends the arranging; Control Center stays open.
    pub(super) fn stop_editing(&mut self) {
        self.editor.escape = held(VK_ESCAPE);
        if let Some(c) = &mut self.center {
            c.center.set_editing(false);
        }
        self.close_gallery();
    }

    pub(super) fn close_gallery(&mut self) {
        if let Some(m) = &mut self.editor.menu {
            m.close(false);
        }
        if let Some(g) = self.editor.gallery.as_mut().filter(|g| !g.ui.is_closing()) {
            g.ui.close();
            g.layer.let_clicks_through();
            g.give_back();
        }
    }

    /// Windows has other colours now. What is open follows without being closed.
    pub(super) fn renew_center(&mut self) {
        self.editor.anew = Some(Anew { age: 0.0, looks: 0, wait: None });
    }

    /// Where Control Center and the gallery are now, and how far their glass blurs.
    fn places_of_glass(&self) -> Vec<(Place, f32)> {
        let place = |win: crate::gfx::canvas::Rect| {
            let (x, y) = self.corner(win);
            (x, y, (win.w * self.k).ceil() as i32, (win.h * self.k).ceil() as i32)
        };
        let gallery = self.editor.gallery.as_ref().map(|g| (place(g.ui.window()), GALLERY_BLUR * self.k));
        self.center.iter().map(|c| (place(c.center.window()), BLUR * self.k)).chain(gallery).collect()
    }

    /// Looks behind what is open for as long as the other programs may still change.
    fn run_glass(&mut self, dt: f32) {
        let (k, dark) = (self.k, self.snapshot.dark);
        if let Some(g) = self.editor.gallery.as_mut().filter(|g| g.ui.is_dark() != dark) {
            g.ui.set_dark(dark);
            g.base = Base::new(&g.ui, &g.behind, k);
        }
        let places = self.places_of_glass();
        let Some(a) = self.editor.anew.as_mut() else { return };
        a.age += dt;
        let shots = match a.wait.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(shots)) => shots,
            _ => Vec::new(),
        };
        a.wait = None;
        // One of them has another size by now, or is gone.
        if !shots.is_empty() && !shots.iter().map(|s| s.at).eq(places.iter().map(|p| p.0)) {
            a.looks -= 1;
        } else if !shots.is_empty() {
            self.wear(shots);
        }
        let e = &mut self.editor;
        let (Some(c), Some(a)) = (&self.center, &mut e.anew) else { return e.anew = None };
        match LOOKS.get(a.looks) {
            None => e.anew = None,
            // The menu of a tile would be on the picture.
            Some(at) if a.age >= *at && e.menu.is_none() => {
                let own = [Some(&c.layer), e.gallery.as_ref().map(|g| &g.layer), e.hand.as_ref().map(|h| &h.layer)];
                a.looks += 1;
                a.wait = Some(look_behind(own.into_iter().flatten().map(Layer::id).collect(), places, e.see));
            }
            _ => {}
        }
    }

    /// Gives what is open the glass for what lies behind it now: first Control Center, then the gallery.
    fn wear(&mut self, shots: Vec<Shot>) {
        let k = self.k;
        let mut shots = shots.into_iter();
        if let (Some(s), Some(c)) = (shots.next().filter(|s| s.px != self.editor.shot.0), &mut self.center) {
            let win = c.center.window();
            c.panes = Panes::new(&s.behind, (win.x * k, win.y * k));
            c.center.refresh();
            if let Some(h) = &mut self.editor.hand {
                h.panes = Panes::with(&self.backdrop, (0.0, 0.0), c.panes.is_white());
            }
            self.editor.keep(s.px, s.at.2);
        }
        if let (Some(s), Some(g)) = (shots.next(), &mut self.editor.gallery)
            && s.behind.picture() != g.behind.picture()
        {
            g.base = Base::new(&g.ui, &s.behind, k);
            g.behind = s.behind;
            g.ui.set_dark(self.snapshot.dark);
        }
    }

    /// Moves everything on that belongs to the tiles. Returns whether another frame is needed.
    pub(super) fn run_arranging(&mut self, at: (f32, f32), dt: f32) -> bool {
        let (k, origin) = (self.k, self.origin);
        self.run_glass(dt);
        self.look_nearby();
        if let Some(c) = &mut self.center {
            c.center.set_clock(self.bar.status.now, self.deeds.timer());
        }
        self.run_tile_menu(at, dt);
        let flying = self.show_hand_tile();
        let Some(g) = &mut self.editor.gallery else {
            // A tile that was let go right before the end still gets to its place.
            if !flying {
                self.editor.hand = None;
            }
            return self.editor.menu.is_some() || flying;
        };
        let free = self.editor.menu.is_none() && !self.center.as_ref().is_some_and(|c| c.center.is_carrying());
        if free
            && let Some(Do::Take(tile, r)) = g.ui.point(at.0, at.1, held(VK_LBUTTON))
            && let Some(c) = &mut self.center
        {
            c.center.take_new(tile, r, at);
        }
        if let Some(c) = &self.center {
            g.ui.set_placed(c.center.layout().0.iter().map(|p| p.kind).collect());
        }
        let flows = g.base.step(dt);
        if g.ui.step(dt) | flows {
            let win = g.ui.window();
            g.ui.paint(&mut g.canvas, &mut self.text, &mut g.base, k);
            g.layer.show(&g.canvas, (win.x * k).round() as i32 + origin.0, (win.y * k).round() as i32 + origin.1);
        }
        g.layer.set_alpha((g.ui.opacity() * 255.0) as u8);
        if g.ui.gone() {
            self.editor.gallery = None;
            return true;
        }
        g.focused |= unsafe { GetForegroundWindow() } == g.layer.hwnd;
        if !g.focused && g.asks < PATIENCE && !g.ui.is_closing() {
            g.asks += 1;
            g.layer.take_keyboard();
        }
        // Without the keyboard it is not told about Escape.
        if !g.focused && !g.ui.is_closing() && held(VK_ESCAPE) {
            self.stop_editing();
        }
        true
    }

    /// Returns whether there is a tile in the hand, or on its way from there.
    fn show_hand_tile(&mut self) -> bool {
        let (k, origin) = (self.k, self.origin);
        let Some(h) = &mut self.editor.hand else { return false };
        let Some((c, r)) = self.center.as_ref().and_then(|c| Some((c, c.center.hand()?))) else {
            h.layer.hide();
            return false;
        };
        // On whole pixels: the glass has to know where it is.
        let (x, y) = ((r.x * k).round(), (r.y * k).round());
        let (w, high) = ((r.w * k).ceil() as i32, (r.h * k).ceil() as i32);
        if (h.canvas.w, h.canvas.h) != (w, high) {
            h.canvas = Canvas::new(w, high);
        }
        c.center.paint_hand(&mut h.canvas, &mut self.text, &h.panes, (x / k, y / k), k);
        h.layer.show(&h.canvas, x as i32 + origin.0, y as i32 + origin.1);
        true
    }

    /// There is news about what the tiles show: those in the gallery show it too.
    pub(super) fn gallery_news(&mut self) {
        let s = self.editor.gallery.is_some().then(|| self.dressed());
        if let (Some(g), Some(s)) = (&mut self.editor.gallery, s) {
            g.ui.set_state(s);
        }
    }

    /// The open panel has a list: that is looked for as long as it is open.
    fn look_nearby(&mut self) {
        let wanted = self.center.as_ref().and_then(|c| c.center.open_panel()).filter(|k| matches!(k, Kind::Wifi | Kind::Bluetooth));
        if wanted != self.editor.near {
            self.editor.near = wanted;
            self.ask_control(controls::Ask::Near(wanted));
        }
    }

    pub(super) fn on_gallery(&mut self, input: Input, at: (f32, f32)) {
        if matches!(input, Input::LeftUp) && self.center.as_ref().is_some_and(|c| c.center.is_carrying()) {
            return self.on_center(input, at);
        }
        let Some(g) = self.editor.gallery.as_mut().filter(|g| !g.ui.is_closing()) else { return };
        let what = match input {
            // With the menu of a tile open a click next to that only closes it.
            Input::LeftDown if self.editor.menu.is_none() => {
                drag::hold(&g.layer);
                g.ui.press(at.0, at.1, &mut self.text);
                None
            }
            Input::LeftUp => {
                drag::release();
                g.ui.release(at.0, at.1, &mut self.text)
            }
            _ => None,
        };
        self.do_for_gallery(what);
    }

    fn do_for_gallery(&mut self, what: Option<Do>) {
        match what {
            Some(Do::Add(tile)) => self.add_tile(tile),
            Some(Do::Done) => self.stop_editing(),
            _ => {}
        }
    }

    fn add_tile(&mut self, tile: Placed) {
        let Some(c) = &mut self.center else { return };
        let there = c.center.layout().has(tile.kind);
        if c.center.add(tile) {
            self.editor.save(c.center.layout(), &self.prefs.pen);
        } else if !there {
            self.editor.gallery.iter_mut().for_each(|g| g.ui.refuse());
        }
    }

    pub(super) fn gallery_wheel(&mut self, at: (f32, f32), notches: f32) {
        self.editor.gallery.iter_mut().for_each(|g| g.ui.wheel(at.0, notches));
    }

    pub(super) fn gallery_letter(&mut self, c: char) {
        self.editor.gallery.iter_mut().for_each(|g| g.ui.insert(c.encode_utf8(&mut [0; 4]), &mut self.text));
    }

    pub(super) fn gallery_key(&mut self, vk: u16, mods: Mods) {
        let carries = self.center.as_ref().is_some_and(|c| c.center.is_carrying());
        if vk == VK_ESCAPE.0 && (carries || self.editor.menu.is_some()) {
            self.editor.menu.iter_mut().for_each(|m| m.close(false));
            if let Some(c) = &mut self.center {
                c.center.let_go(true);
            }
            return;
        }
        let Some(g) = &mut self.editor.gallery else { return };
        if mods.alt && !mods.ctrl {
            if vk == VK_F4.0 {
                self.stop_editing();
            }
            return;
        }
        let held = Held { ctrl: mods.ctrl && !mods.alt, shift: mods.shift };
        if held.ctrl && vk == b'V' as u16 || held.shift && vk == VK_INSERT.0 {
            if let Some(text) = spotlight::clipboard() {
                g.ui.insert(&text, &mut self.text);
            }
            return;
        }
        let Some(key) = spotlight::key_of(vk, held) else { return };
        if matches!(key, Key::Copy | Key::Cut) && !g.ui.selected().is_empty() {
            spotlight::set_clipboard(g.layer.hwnd, g.ui.selected());
        }
        let what = g.ui.key(key, held, &mut self.text);
        self.do_for_gallery(what);
    }

    /// Another window has the keyboard now. If that was not our doing the user has gone there.
    pub(super) fn gallery_left(&mut self, window: isize) {
        if self.editor.gallery.as_ref().is_some_and(|g| g.layer.id() == window && g.focused && !g.ui.is_closing()) {
            self.close_menu();
        }
    }

    // ---- the menu of a tile

    /// Opens it at a point of the grid, if there is a tile.
    pub(super) fn open_size_menu(&mut self, at: (f32, f32)) {
        let (k, points) = (self.k, (self.free().2, self.points().1));
        let Some(tile) = self.center.as_ref().and_then(|c| c.center.tile_at(at.0, at.1)) else { return };
        let sign = self.sign_in_bar(tile.kind);
        self.editor.menu = Popup::open(rows(tile, sign), at, self.origin, points, k, self.snapshot.dark, &mut self.text);
    }

    /// Whether the sign that belongs to a tile is in the menu bar; `None` for a tile without one.
    fn sign_in_bar(&self, kind: Kind) -> Option<bool> {
        let s = &self.settings.bar.signs;
        match kind {
            Kind::Wifi => Some(s.network),
            Kind::Sound => Some(s.sound),
            Kind::Battery => Some(s.battery),
            Kind::Search => Some(s.search),
            _ => None,
        }
    }

    fn run_tile_menu(&mut self, at: (f32, f32), dt: f32) {
        let Some(m) = &mut self.editor.menu else { return };
        let chosen = m.step(at, dt, &mut self.text);
        if m.gone() {
            self.editor.menu = None;
        }
        let Some(change) = chosen else { return };
        let Some(c) = &mut self.center else { return };
        match change {
            Change::Size(kind, size) => {
                if !c.center.resize(kind, size) && c.center.layout().size(kind) != Some(size) {
                    self.editor.gallery.iter_mut().for_each(|g| g.ui.refuse());
                }
            }
            Change::Remove(kind) => {
                c.center.remove(kind);
            }
            Change::Sign(kind, on) => return self.show_sign(kind, on),
        }
        self.editor.save(c.center.layout(), &self.prefs.pen);
    }

    pub(super) fn show_sign(&mut self, kind: Kind, on: bool) {
        if self.sign_in_bar(kind) != Some(!on) {
            return;
        }
        let mut new = self.settings.bar;
        match kind {
            Kind::Wifi => new.signs.network = on,
            Kind::Sound => new.signs.sound = on,
            Kind::Battery => new.signs.battery = on,
            Kind::Search => new.signs.search = on,
            _ => return,
        }
        self.adopt_prefs(new);
    }

    // ---- what the tiles do

    /// The tiles stay as they are now.
    pub(super) fn keep_tiles(&mut self) {
        if let Some(c) = &self.center {
            self.editor.save(c.center.layout(), &self.prefs.pen);
        }
    }

    /// What Control Center shows: the news of Windows, and what only Orchard knows.
    pub(super) fn dressed(&self) -> State {
        State { now: self.bar.status.now, timer: self.deeds.timer(), stage: Some(self.stage.is_on()), ..self.controls.clone() }
    }

    /// Starts a timer, one of those that Spotlight knows too, or with no minutes stops the one that is over first.
    pub(super) fn set_timer(&mut self, minutes: u32) {
        if minutes == 0 { self.deeds.stop_timer() } else { self.do_task(Task::Timer { wait: minutes * 60 }) }
    }

    /// Does what a tile that is only a button is for.
    pub(super) fn run_tile(&mut self, kind: Kind) {
        if kind == Kind::Overview {
            return self.open_mission();
        }
        self.close_menu();
        match kind {
            Kind::Shot => actions::press_later(actions::SHOT),
            Kind::Record => actions::press_later(actions::RECORD),
            Kind::Cast => actions::press_later(actions::CAST),
            Kind::Desktop => actions::press_later(actions::DESKTOP),
            Kind::Notices => actions::press_later(actions::CALENDAR),
            Kind::Quick => actions::press_later(actions::CONTROLS),
            Kind::Apps => self.toggle_spotlight(View::Apps),
            Kind::Search => self.toggle_spotlight(View::All),
            Kind::Lock => actions::power(actions::Power::Lock),
            Kind::Sleep => actions::power(actions::Power::Sleep),
            Kind::Calculator => actions::open("calc.exe"),
            Kind::Notes => actions::open("notepad.exe"),
            Kind::Tasks => actions::open("taskmgr.exe"),
            Kind::Settings => actions::open("ms-settings:"),
            _ => actions::open(page_of(kind, self.controls.net.via)),
        }
    }
}

/// The page of Windows about a tile.
pub fn page_of(kind: Kind, via: Via) -> &'static str {
    match kind {
        Kind::Wifi => network_page(via),
        Kind::Bluetooth => "ms-settings:bluetooth",
        Kind::Share => "ms-settings:crossdevice",
        Kind::Focus => "ms-settings:notifications",
        Kind::Sound | Kind::Mic => "ms-settings:sound",
        Kind::Display => "ms-settings:display",
        Kind::Night => "ms-settings:nightlight",
        Kind::Dark => "ms-settings:colors",
        Kind::Battery => "ms-settings:powersleep",
        Kind::Saver => "ms-settings:batterysaver",
        Kind::Clock | Kind::Timer => "ms-clock:",
        _ => "ms-settings:",
    }
}

fn rows(tile: Placed, sign: Option<bool>) -> Vec<Item<Change>> {
    let sizes = tile.kind.about().sizes;
    let names = [t("Маленький", "Small"), t("Средний", "Medium"), t("Большой", "Large")];
    let mut all = Vec::new();
    if sizes.len() > 1 {
        all.push(Item::dead(t("Размер", "Size")));
        all.extend(sizes.iter().zip(names).map(|(s, name)| Item::new(name, Change::Size(tile.kind, *s)).checked(*s == tile.size)));
        all.push(Item::separator());
    }
    if let Some(on) = sign {
        all.push(Item::dead(t("В строке меню", "Show in Menu Bar")));
        all.push(Item::new(t("Показывать", "Always Show"), Change::Sign(tile.kind, true)).checked(on));
        all.push(Item::new(t("Не показывать", "Never Show"), Change::Sign(tile.kind, false)).checked(!on));
        all.push(Item::separator());
    }
    all.push(Item::new(t("Удалить", "Remove"), Change::Remove(tile.kind)));
    all
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;

    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let f = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&f).unwrap();
        f
    }

    #[test]
    fn the_arrangement_is_written_before_orchard_ends() {
        let folder = folder("tiles");
        let file = folder.join("tiles.txt");
        let pen = config::Pen::for_file(folder.join("settings.txt"));
        assert!(!file.exists(), "nothing is written before the first change");
        let mut l = Layout::default();
        for kind in [Kind::Cast, Kind::Share] {
            l.remove(kind);
            pen.tiles(l.text());
        }
        drop(pen);
        assert_eq!(Layout::parse(&std::fs::read_to_string(&file).unwrap()), Some(l));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "no half of a file is left");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The whole desk on displays that do not exist: nothing is shown, and the file is in a folder of the test.
    #[test]
    fn tiles_are_arranged_from_the_first_click_to_the_file() {
        use crate::ui::bar::Part;
        use crate::ui::control::layout::{Placed, span};
        use crate::win::displays::tests::{MAIN, NEXT, Stand, turn, window_called, within};
        use crate::win::window::Event;
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        let file = config::folder().join("tiles.txt");
        assert!(!file.exists() && s.desk.editor.layout == Layout::default());
        let away = (NEXT.origin.0 + 40, NEXT.bottom() - 300);
        let frames = |s: &mut Stand, p: (i32, i32), n: usize| (0..n).for_each(|_| {
            s.desk.frame(p, 1.0 / 144.0);
        });
        // Points of the display in use as pixels of the desktop.
        let px = |s: &Stand, (x, y): (f32, f32)| ((x * s.desk.k) as i32 + s.desk.origin.0, (y * s.desk.k) as i32 + s.desk.origin.1);
        let press = |s: &mut Stand, at: (f32, f32), all: [Input; 2]| {
            let (id, (x, y)) = (s.desk.center.as_ref().unwrap().layer.id(), px(s, at));
            all.into_iter().for_each(|i| s.desk.handle(Event::Mouse(id, i, x, y)));
        };
        const LEFT: [Input; 2] = [Input::LeftDown, Input::LeftUp];

        s.desk.controls = State { sound: Some(0.5), display: Some(0.5), ..State::default() };

        // On the second display: the button under the tiles leads to the gallery there.
        s.click(1, Part::Controls);
        frames(&mut s, away, 60);
        let r = window_called("Orchard Control Center").unwrap();
        let (screen, left) = (s.desk.points(), s.desk.center.as_ref().unwrap().center.left());
        // Seven rows of tiles, and what lies between them and the button.
        let button = (left + span(4) * 0.5, 33.0 + 7.0 * 76.0 + 14.0);
        press(&mut s, button, LEFT);
        frames(&mut s, away, 60);
        assert!(s.desk.center.as_ref().unwrap().center.is_editing());
        let g = window_called("Orchard Gallery").unwrap();
        assert!(within(g, &NEXT) && g.2 < r.2 - 400, "{g:?}");
        assert!(window_called("Orchard Control Center").unwrap().3 > r.3, "there is room for more tiles now");
        assert!(s.desk.editor.explains(10, s.desk.editor.last) && !s.desk.editor.explains(10, 11));

        // A search, and Enter for what was found.
        "кальк".chars().for_each(|c| s.desk.gallery_letter(c));
        let none = Mods { ctrl: false, shift: false, alt: false };
        s.desk.gallery_key(VK_RETURN.0, none);
        let last = Placed { kind: Kind::Calculator, size: Size::Small };
        assert_eq!(s.desk.editor.layout.0.last(), Some(&last));

        // The menu of the tile for sound opens on this display.
        press(&mut s, (left + 60.0, 33.0 + 4.0 * 76.0 + 14.0), [Input::RightDown, Input::RightUp]);
        frames(&mut s, away, 1);
        let menu = window_called("Orchard Menu");
        assert!(s.desk.editor.menu.is_some() && menu.is_some_and(|r| within(r, &NEXT) && r.1 > 300), "{menu:?}");
        s.desk.gallery_key(VK_ESCAPE.0, none);
        frames(&mut s, away, 60);
        assert!(s.desk.editor.menu.is_none() && s.desk.editor.gallery.is_some(), "only the menu has gone");

        // A drag all the way up copies a sign to all bars, without taking it from this grid.
        s.desk.show_sign(Kind::Sound, false);
        assert!(!s.desk.settings.bar.signs.sound);
        let before = s.desk.editor.layout.clone();
        let c = &mut s.desk.center.as_mut().unwrap().center;
        let sound = c.tile_rect(Kind::Sound).unwrap();
        c.press(sound.cx(), sound.cy());
        c.point(left, 12.0, true);
        s.desk.on_center(Input::LeftUp, (left, 12.0));
        assert!(s.desk.settings.bar.signs.sound && s.desk.bar.signs.sound);
        assert_eq!(s.desk.center.as_ref().unwrap().center.layout(), &before);
        frames(&mut s, away, 60);

        // A tile in the hand has a window of its own.
        let calculator = Placed { kind: Kind::Lock, size: Size::Small };
        s.desk.center.as_mut().unwrap().center.take_new(calculator, crate::gfx::canvas::Rect::new(500.0, 300.0, 63.0, 63.0), (520.0, 330.0));
        s.desk.show_hand_tile();
        assert!(within(window_called("Orchard Tile").unwrap(), &NEXT));
        s.desk.center.as_mut().unwrap().center.let_go(true);

        // Escape first empties the field, then ends the arranging, and Control Center stays.
        s.desk.gallery_key(VK_ESCAPE.0, none);
        assert!(!s.desk.editor.gallery.as_ref().unwrap().ui.is_closing());
        s.desk.gallery_key(VK_ESCAPE.0, none);
        frames(&mut s, away, 60);
        assert!(s.desk.editor.gallery.is_none() && s.desk.center.as_ref().is_some_and(|c| !c.center.is_editing()));
        assert!(window_called("Orchard Gallery").is_none() && window_called("Orchard Tile").is_none());

        // The next time everything is as it was left, on whichever display.
        s.desk.close_menu();
        s.desk.prefs.pen = config::Pen::new();
        assert_eq!(Layout::parse(&std::fs::read_to_string(&file).unwrap()), Some(s.desk.editor.layout.clone()));
        assert_eq!(Host::new().layout.0.last(), Some(&last));
        s.settle(away);

        // A display that is taken away takes with it what was open there.
        s.click(1, Part::Controls);
        frames(&mut s, away, 60);
        s.desk.edit_tiles();
        frames(&mut s, away, 10);
        assert!(s.desk.editor.gallery.is_some() && screen == s.desk.points());
        s.plug(&[MAIN]);
        assert!(s.desk.center.is_none() && s.desk.editor.gallery.is_none() && s.desk.editor.hand.is_none());
        s.settle((1000, 1000));
    }

    #[test]
    fn what_is_open_gets_dark_together_with_windows() {
        use crate::ui::bar::Part;
        use crate::win::displays::tests::{MAIN, Stand, turn};
        use crate::win::worker::Snapshot;
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let wait = |s: &mut Stand| {
            let began = std::time::Instant::now();
            while s.desk.editor.anew.is_some() {
                s.desk.frame((1000, 1000), 0.05);
                std::thread::sleep(std::time::Duration::from_millis(5));
                assert!(began.elapsed().as_secs() < 20);
            }
        };
        // How bright the middle of a canvas is.
        let light = |c: &Canvas| c.px[(c.h / 2 * c.w) as usize..][..c.w as usize].iter().filter(|p| p[3] == 255).map(|p| p[1] as f32).sum::<f32>() / c.w as f32;
        s.click(0, Part::Controls);
        s.desk.frame((1000, 1000), 0.05);
        s.desk.edit_tiles();
        // First there is a white window behind everything, and then the same one with its dark colours.
        s.desk.editor.see = |_, _, w, h| vec![[250, 250, 250, 255]; (w * h) as usize];
        s.desk.renew_center();
        wait(&mut s);
        let bright = light(&s.desk.editor.gallery.as_ref().unwrap().canvas);
        assert!(!s.desk.center.as_ref().unwrap().panes.is_white());
        s.desk.editor.see = |_, _, w, h| vec![[30, 30, 30, 255]; (w * h) as usize];
        let now = Snapshot { dark: true, ..s.desk.snapshot.clone() };
        s.desk.take_snapshot(now);
        s.desk.frame((1000, 1000), 0.05);
        let at_once = light(&s.desk.editor.gallery.as_ref().unwrap().canvas);
        assert!(at_once < bright * 0.6, "the gallery does not wait for the others: {at_once}, {bright}");
        wait(&mut s);
        let c = s.desk.center.as_ref().expect("it stays open");
        assert!(c.panes.is_white() && c.center.is_editing() && s.desk.editor.gallery.as_ref().is_some_and(|g| g.ui.is_dark() && !g.ui.is_closing()));
        // Later nothing is looked at any more, and with nothing open not at all.
        s.desk.close_menu();
        s.desk.renew_center();
        s.settle((1000, 1000));
        assert!(s.desk.editor.anew.is_none());
    }

    /// A small window appears in the upper left corner of the main display for a moment:
    /// `cargo test --profile quick --lib -- --ignored --nocapture a_window_is_not_in_its_own_glass`
    #[test]
    #[ignore = "shows a small window for a moment"]
    fn a_window_is_not_in_its_own_glass() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        window::register();
        let mut layer = Layer::new(w!("Orchard Test")).unwrap();
        let mut c = Canvas::new(24, 24);
        c.px.fill([255, 0, 255, 255]);
        layer.show(&c, 40, 80);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let own = |px: &[[u8; 4]]| px.iter().filter(|p| p[0] > 250 && p[1] < 5 && p[2] > 250).count();
        let there = window::capture(40, 80, 24, 24);
        assert_eq!(own(&there), 24 * 24, "it is there: {:?}", there[300]);
        let began = std::time::Instant::now();
        let shots = look_behind(vec![layer.id()], vec![((40, 80, 24, 24), 4.0)], window::capture).recv().unwrap();
        println!("a look behind it took {:?}", began.elapsed());
        assert_eq!(own(&shots[0].px), 0);
        let _ = unsafe { DwmFlush().and_then(|_| DwmFlush()) };
        assert_eq!(own(&window::capture(40, 80, 24, 24)), 24 * 24, "and on every other picture it is there again");
    }

    #[test]
    fn nothing_lies_under_a_dock_at_the_side() {
        use crate::ui::bar::Part;
        use crate::ui::side::Side;
        use crate::win::displays::tests::{MAIN, Stand, turn, window_called};
        let _turn = turn();
        for side in [Side::Right, Side::Left] {
            let mut s = Stand::new(&[MAIN], |s| s.dock_side = side);
            let (k, (left, _, right, _)) = (s.desk.k, s.desk.free());
            assert!(if side == Side::Right { right < MAIN.points().0 - 30.0 } else { left > 30.0 }, "{side:?}: {left} {right}");
            s.click(0, Part::Controls);
            s.desk.frame((1000, 1000), 0.01);
            s.desk.edit_tiles();
            for name in ["Orchard Control Center", "Orchard Gallery"] {
                s.desk.frame((1000, 1000), 0.01);
                let r = window_called(name).unwrap();
                assert!(r.2 <= (right * k).ceil() as i32 + 1 && r.0 >= (left * k) as i32 - 60, "{name} {side:?}: {r:?}, free {left} to {right}");
            }
            s.desk.close_menu();
        }
    }

    #[test]
    fn the_tile_and_spotlight_have_the_same_timers() {
        use crate::win::displays::tests::{MAIN, Stand, turn};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        assert!(s.desk.dressed().timer.is_none() && s.desk.dressed().stage == Some(false));
        s.desk.do_task(Task::Timer { wait: 600 });
        s.desk.set_timer(5);
        assert_eq!(s.desk.timers(), [600, 300]);
        assert!(s.desk.dressed().timer.is_some_and(|t| (298.0..=300.0).contains(&t)), "the one that is over first");
        s.desk.set_timer(0);
        assert_eq!(s.desk.timers(), [600]);
    }

    #[test]
    fn the_menu_has_the_sizes_and_the_sign_of_its_tile() {
        // Scene 108: the size, whether it is in the menu bar, and the way out.
        let all = rows(Placed { kind: Kind::Sound, size: Size::Long }, Some(true));
        let commands: Vec<_> = all.iter().filter_map(|i| i.command.map(|c| (c, i.checked))).collect();
        let size = |s| Change::Size(Kind::Sound, s);
        assert_eq!(commands, [(size(Size::Small), false), (size(Size::Wide), false), (size(Size::Long), true), (Change::Sign(Kind::Sound, true), true), (Change::Sign(Kind::Sound, false), false), (Change::Remove(Kind::Sound), false)]);
        assert_eq!(all.iter().filter(|i| i.is_separator()).count(), 2);
        assert_eq!(rows(Placed { kind: Kind::Lock, size: Size::Small }, None).len(), 6);
    }

    #[test]
    fn every_tile_that_leads_somewhere_has_its_page() {
        for a in crate::ui::control::tiles::ALL {
            assert!(page_of(a.kind, Via::Cable).starts_with("ms-"));
        }
        assert_ne!(page_of(Kind::Wifi, Via::Cable), page_of(Kind::Wifi, Via::Wifi(2)));
    }
}
