//! Where the Dock stands and when it is there: its edge, hiding, the size of its icons, and the menu of the line before
//! the folders, which changes all of that at once and writes it down.

use windows::Win32::UI::Input::KeyboardAndMouse::{SetCapture, VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{IDC_SIZENS, IDC_SIZEWE};

use super::popup::Popup;
use super::{Command, Desk, drag, full, genie, held, settings_file, window};
use crate::gfx::canvas::Rect;
use crate::ui::bar;
use crate::ui::genie::Effect;
use crate::ui::menu::{self, Item, Menu};
use crate::ui::motion::Drawer;
use crate::ui::side::Side;
use crate::ui::t;

/// How long the Dock takes to come out at another edge and to leave the old one, and for how long there is none in
/// between: measured in the chapter «Снизу → слева → снизу», where both ways are even.
const COME: f32 = 0.47;
const LEAVE: f32 = 0.42;
const BETWEEN: f32 = 0.10;
/// How far beside its icon a menu begins at the side, and how far below its upper end the middle of the icon is.
const BESIDE: f32 = 24.0;
const BELOW: f32 = 27.0;

/// How the Dock comes out of the edge and goes back when nothing else is asked for.
pub fn drawer() -> Drawer {
    Drawer::new(0.16, 0.185)
}

/// What the menu of the line changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Set {
    Hide(bool),
    Magnify(bool),
    Apps(bool),
    Windows(bool),
    Side(Side),
    Minimize(Effect),
}

/// The Dock on its way from one edge to another.
#[derive(Default)]
pub struct Walk {
    to: Option<Side>,
    /// It is out of sight for so long already.
    waited: f32,
    coming: bool,
}

impl Walk {
    fn begin(&mut self, to: Side, drawer: &mut Drawer) {
        (self.to, self.waited, self.coming) = (Some(to), 0.0, false);
        *drawer = drawer.evenly(COME, LEAVE);
    }

    /// Whether the Dock has to be away for it.
    pub fn is_away(&self) -> bool {
        self.to.is_some()
    }

    /// One frame, after the drawer has moved. Returns the new edge in the moment in which the Dock changes there.
    pub fn step(&mut self, drawer: &mut Drawer, dt: f32) -> Option<Side> {
        if self.coming && (drawer.offset() == 0.0 || drawer.gone()) {
            let gone = drawer.gone();
            (self.coming, *drawer) = (false, self::drawer());
            if gone {
                drawer.step(true, 1.0);
            }
        }
        if self.to.is_none() || !drawer.gone() {
            return None;
        }
        self.waited += dt;
        let to = self.to.take_if(|_| self.waited > BETWEEN)?;
        self.coming = true;
        Some(to)
    }
}

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

/// The menu of the line, as on a Mac.
fn line_menu(s: &super::config::Settings) -> Vec<Item<Command>> {
    let (hides, magnifies, side, effect) = (s.dock_hide, s.magnify, s.dock_side, s.minimize);
    let row = |text: &str, s: Set| Item::new(text, Command::Dock(s));
    let edge = |s: Side| {
        let name = match s {
            Side::Left => t("Слева", "Left"),
            Side::Bottom => t("Снизу", "Bottom"),
            Side::Right => t("Справа", "Right"),
        };
        row(name, Set::Side(s)).checked(s == side)
    };
    let away = [(Effect::Genie, t("Джинн", "Genie Effect")), (Effect::Scale, t("Простое уменьшение", "Scale Effect"))];
    vec![
        row(if hides { t("Выключить автоскрытие", "Turn Hiding Off") } else { t("Включить автоскрытие", "Turn Hiding On") }, Set::Hide(!hides)),
        row(if magnifies { t("Выключить увеличение", "Turn Magnification Off") } else { t("Включить увеличение", "Turn Magnification On") }, Set::Magnify(!magnifies)),
        Item::dead(t("Размещение на экране", "Position on Screen")).with(Side::ALL.map(edge).into()),
        Item::dead(t("Убирать в Dock с эффектом", "Minimize Using")).with(away.map(|(e, name)| row(name, Set::Minimize(e)).checked(effect == Some(e))).into()),
        Item::separator(),
        row(t("Показывать «Приложения»", "Show Apps in Dock"), Set::Apps(!s.dock_apps)).checked(s.dock_apps),
        row(t("Свёрнутые окна перед Корзиной", "Show Minimized Windows by Trash"), Set::Windows(!s.dock_windows)).checked(s.dock_windows),
        Item::new(t("Меню «Пуск»", "Start Menu"), Command::Keys(super::actions::START)),
        Item::new(t("Настройки Dock…", "Dock Settings…"), settings_file()),
    ]
}

impl Desk {
    /// Takes over what the settings say about the Dock.
    pub(super) fn follow_dock_settings(&mut self) {
        let s = &self.settings;
        self.dock.set_sizes(s.size, if s.magnify { s.zoom } else { 0.0 });
        self.dock.set_side(s.dock_side, bar::HEIGHT);
        self.shelf.upright = s.dock_side.is_upright();
    }

    pub(super) fn set_dock(&mut self, what: Set) {
        let pen = &self.prefs.pen;
        match what {
            Set::Hide(on) => {
                pen.write(vec![("dock_hide", yes(on))]);
                self.settings.dock_hide = on;
                full::listen_on_desktop(on || self.settings.bar.hide.on_desktop());
                self.on(self.displays.dock, Desk::reserve_dock);
            }
            Set::Apps(on) => {
                pen.write(vec![("dock_apps", yes(on))]);
                self.settings.dock_apps = on;
                self.refresh_tiles();
            }
            Set::Windows(on) => {
                pen.write(vec![("dock_windows", yes(on))]);
                self.settings.dock_windows = on;
                if self.check_minis() {
                    self.refresh_tiles();
                }
            }
            Set::Magnify(on) => {
                pen.write(vec![("magnify", yes(on))]);
                self.settings.magnify = on;
                self.dock.set_sizes(self.settings.size, if on { self.settings.zoom } else { 0.0 });
            }
            Set::Side(side) if side == self.settings.dock_side => {}
            Set::Side(side) => {
                pen.write(vec![("dock_side", side.word())]);
                self.settings.dock_side = side;
                self.close_spread();
                self.walk.begin(side, &mut self.dock_drawer);
            }
            Set::Minimize(effect) => {
                pen.write(vec![("minimize", if effect == Effect::Genie { "genie" } else { "scale" })]);
                self.settings.minimize = Some(effect);
                match &self.genie {
                    Some(g) => drop(g.send(genie::Ask::Effect(effect))),
                    None => self.genie = genie::Genie::start(effect, vec![self.dock_layer.id(), self.bar_layer.id()]),
                }
            }
        }
        self.dock_dirty = true;
    }

    /// One frame of the way to another edge. Returns whether the Dock has to be away for it.
    pub(super) fn run_walk(&mut self, dt: f32) -> bool {
        if self.walk.step(&mut self.dock_drawer, dt).is_some() {
            self.turn_dock();
        }
        self.walk.is_away()
    }

    // ---- the line

    /// The button went down on the line: from now on the size of the icons follows the pointer.
    pub(super) fn touch_line(&mut self, at: (f32, f32)) -> bool {
        if !self.dock.is_line(at) {
            return false;
        }
        self.dock.take_line(at);
        unsafe { SetCapture(self.dock_layer.hwnd) };
        true
    }

    /// Follows the pointer with the line and gives it its look over that. Returns whether another frame is needed.
    pub(super) fn run_line(&mut self, at: (f32, f32), over: bool) -> bool {
        let pulled = self.dock.is_pulled();
        let on = pulled || over && self.menu.is_none() && !self.dock.carries() && self.dock.is_line(at);
        let look = if self.dock.side().is_upright() { IDC_SIZEWE } else { IDC_SIZENS };
        window::set_pointer(self.dock_layer.hwnd, on.then_some(look));
        if !pulled {
            return false;
        }
        if held(VK_ESCAPE) {
            self.dock.set_sizes(self.settings.size, if self.settings.magnify { self.settings.zoom } else { 0.0 });
            self.dock.let_line_go();
            drag::release();
        } else if held(VK_LBUTTON) {
            self.dock.pull_line(at);
        } else {
            self.leave_line();
        }
        self.dock_dirty = true;
        true
    }

    /// The line was let go. Returns whether it was in the hand.
    pub(super) fn leave_line(&mut self) -> bool {
        let Some(size) = self.dock.let_line_go() else { return false };
        drag::release();
        if (size - self.settings.size).abs() > 0.05 {
            self.settings.size = size;
            self.prefs.pen.write_length("size", size);
            // Windows get their room only now: they would be resized with every step otherwise.
            self.reserve_dock();
        }
        self.dock_dirty = true;
        true
    }

    /// Opens the menu of the line, if that is at this point.
    pub(super) fn open_line_menu(&mut self, at: (f32, f32)) {
        if let Some(r) = self.dock.line().filter(|_| self.dock.is_line(at)) {
            let items = line_menu(&self.settings);
            self.bar.open = None;
            self.open_dock_menu(items, r);
        }
    }

    /// Opens a menu over something in the Dock, or next to it when the Dock stands at a side. Then it has no tail: names
    /// have none there either.
    pub(super) fn open_dock_menu(&mut self, items: Vec<Item<Command>>, r: Rect) {
        let side = self.dock.side();
        if side == Side::Bottom {
            return self.open_menu(items, r.cx(), r.y - 24.0, true);
        }
        self.clear_the_screen();
        let points = self.points();
        let mut menu = Menu::new(items, 0.0, 0.0, false, points, &mut self.text);
        menu.dark = self.snapshot.dark;
        menu.wait = menu::DOCK_BRANCH;
        menu.rect.x = if side == Side::Left { r.right() + BESIDE } else { r.x - BESIDE - menu.rect.w }.round();
        menu.rect.y = (r.cy() - BELOW).round();
        menu.keep_between(bar::HEIGHT + 6.0, points.1 - 6.0);
        self.watch_buttons();
        self.menu = Popup::show(menu, self.origin, points, self.k);
        self.displays.menu = self.displays.here();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part of the Dock that is seen so many seconds after it was sent to another edge, and the edge.
    fn walk(seconds: f32) -> (f32, Side) {
        let (mut w, mut d, mut side) = (Walk::default(), drawer(), Side::Bottom);
        w.begin(Side::Left, &mut d);
        for _ in 0..(seconds * 480.0).round() as i32 {
            d.step(w.is_away(), 1.0 / 480.0);
            side = w.step(&mut d, 1.0 / 480.0).unwrap_or(side);
        }
        (1.0 - d.offset(), side)
    }

    #[test]
    fn it_leaves_one_edge_and_comes_out_at_another_as_on_a_mac() {
        // The breadth that is seen of 28 pixels, by the milliseconds of the recording. The first way begins at 4320, the
        // second one at 768.
        let leaving = [(4367, 25), (4450, 19), (4534, 14), (4617, 8), (4641, 7), (4700, 2), (4784, 0)];
        let coming = [(785, 1), (827, 4), (869, 6), (910, 8), (952, 11), (994, 14), (1035, 17), (1107, 19), (1190, 24), (1274, 28)];
        for (ms, wide) in leaving {
            let (part, side) = walk((ms - 4320) as f32 / 1000.0);
            assert!((part - wide as f32 / 28.0).abs() < 0.05 && side == Side::Bottom, "{ms}: {part}");
        }
        for (ms, wide) in coming {
            let (part, side) = walk(LEAVE + BETWEEN + (ms - 768) as f32 / 1000.0);
            assert!((part - wide as f32 / 28.0).abs() < 0.055 && side == Side::Left, "{ms}: {part}");
        }
        let (mut w, mut d) = (Walk::default(), drawer());
        w.begin(Side::Right, &mut d);
        for _ in 0..600 {
            d.step(w.is_away(), 1.0 / 480.0);
            w.step(&mut d, 1.0 / 480.0);
        }
        d.step(true, 0.1);
        assert!(!w.coming && (1.0 - d.offset() - 0.626).abs() < 0.05, "from then on it hides as before: {}", d.offset());
    }

    #[test]
    fn a_dock_that_hides_changes_its_edge_out_of_sight() {
        let (mut w, mut d) = (Walk::default(), drawer());
        d.step(true, 1.0);
        w.begin(Side::Left, &mut d);
        let mut at = None;
        for _ in 0..200 {
            d.step(true, 1.0 / 144.0);
            at = w.step(&mut d, 1.0 / 144.0).or(at);
        }
        assert!(at == Some(Side::Left) && d.gone() && !w.is_away() && !w.coming);
    }

    #[test]
    fn the_menu_of_the_line_says_what_is_and_offers_the_rest() {
        let items = line_menu(&super::super::config::Settings { minimize: Some(Effect::Scale), ..Default::default() });
        let names: Vec<&str> = items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(names, ["Включить автоскрытие", "Выключить увеличение", "Размещение на экране", "Убирать в Dock с эффектом", "", "Показывать «Приложения»", "Свёрнутые окна перед Корзиной", "Меню «Пуск»", "Настройки Dock…"]);
        let ticks = |i: usize| items[i].more.iter().filter(|m| m.checked).map(|m| m.text.as_str()).collect::<Vec<_>>();
        assert_eq!((ticks(2), ticks(3)), (vec!["Снизу"], vec!["Простое уменьшение"]));
        assert!(matches!(items[0].command, Some(Command::Dock(Set::Hide(true)))) && matches!(items[1].command, Some(Command::Dock(Set::Magnify(false)))));
        assert!(!items[6].checked && matches!(items[6].command, Some(Command::Dock(Set::Windows(true)))));
        assert!(items[5].checked && matches!(items[5].command, Some(Command::Dock(Set::Apps(false)))));
        let other = line_menu(&super::super::config::Settings { minimize: None, dock_apps: false, ..Default::default() });
        assert!(!other[5].checked && matches!(other[5].command, Some(Command::Dock(Set::Apps(true)))));
        assert!(other[3].more.iter().all(|m| !m.checked), "windows go as Windows does it");
    }
}
