//! The window with the settings of the menu bar: what it changes acts at once and is remembered.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use super::config::Pen;
use super::popup::Popup;
use super::window::{Input, Layer, Mods};
use super::{Command, Desk, apps, cursor, drag, full, held};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::text::Text;
use crate::ui::bar::{self, Part};
use crate::ui::finder::{Key, SHADOW};
use crate::ui::menu::{Item, Menu};
use crate::ui::motion::Ramp;
use crate::ui::prefs::{self as ui, Act, Base, Choice, Facts, Prefs, RADIUS, Window};
use crate::ui::t;

/// How long the window takes to come and to go.
const FADE: f32 = 0.11;

pub struct Host {
    open: Option<Open>,
    /// Where the window was when it was closed.
    corner: Option<(i32, i32)>,
    pub pen: Pen,
}

struct Open {
    ui: Window,
    /// The window and, right behind it, its shadow, which lets the mouse through.
    layer: Layer,
    shadow: Layer,
    margin: i32,
    canvas: Canvas,
    base: Base,
    /// The base was made for other colours or another wallpaper.
    stale: bool,
    corner: (i32, i32),
    /// The window goes with the pointer, which is so far from its corner.
    grab: Option<(i32, i32)>,
    menu: Option<Popup<Choice>>,
    /// Seconds since the button of the mouse is up although nobody has told so.
    loose: f32,
    shown: Ramp,
    closing: bool,
    /// How often it may still ask for the keyboard: Windows can need a moment before it hands that over.
    asks: u8,
}

impl Host {
    pub fn new() -> Host {
        Host { open: None, corner: None, pen: Pen::new() }
    }

    pub fn owns(&self, window: isize) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.id() == window)
    }

    /// Whether it is the window in front, as far as the caller knows.
    pub fn is_front(&self, window: isize) -> bool {
        window != 0 && self.owns(window)
    }

    /// Whether what is typed belongs to it.
    pub fn has_keys(&self) -> bool {
        self.open.as_ref().is_some_and(Open::is_active)
    }

    /// The wallpaper or the colours have changed.
    pub fn refresh(&mut self) {
        self.open.iter_mut().for_each(|o| o.stale = true);
    }

    pub fn close(&mut self) {
        if let Some(o) = self.open.as_mut().filter(|o| !o.closing) {
            o.closing = true;
            o.menu = None;
            o.layer.let_clicks_through();
            self.corner = Some(o.corner);
        }
    }

    /// Takes it off the screen at once.
    pub fn drop_now(&mut self) {
        (self.open, self.corner) = (None, None);
    }

    pub fn wheel(&mut self, notches: f32) {
        self.open.iter_mut().filter(|o| o.menu.is_none()).for_each(|o| o.ui.wheel(notches));
    }
}

impl Open {
    fn is_active(&self) -> bool {
        !self.closing && unsafe { GetForegroundWindow() } == self.layer.hwnd
    }

    /// Whoever lies behind it is in front from now on. Windows by itself would take the shadow, to which it belongs.
    fn hand_over(&self) {
        unsafe {
            if GetForegroundWindow() == self.layer.hwnd
                && let Some(next) = apps::stacked(false).into_iter().find(|w| w.hwnd != self.layer.id() && !w.minimized)
            {
                let _ = SetForegroundWindow(HWND(next.hwnd as *mut _));
            }
        }
    }

    fn place(&self) {
        let (x, y) = self.corner;
        let to = |l: &Layer, d: i32| unsafe { SetWindowPos(l.hwnd, None, x - d, y - d, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
        let _ = to(&self.shadow, self.margin);
        let _ = to(&self.layer, 0);
    }

    /// A point of the window, in points from its corner.
    fn point(&self, (x, y): (i32, i32), k: f32) -> (f32, f32) {
        ((x - self.corner.0) as f32 / k, (y - self.corner.1) as f32 / k)
    }

    /// Opens the menu of a choice over its button. The display begins at `origin`.
    fn open_menu(&mut self, m: ui::Menu, origin: (i32, i32), screen: (f32, f32), k: f32, text: &mut Text) {
        let rows = m.rows();
        let now = rows.iter().position(|r| r.1 == m.now).unwrap_or(0);
        let items = rows.into_iter().map(|(name, c)| Item::new(name, c).checked(c == m.now)).collect();
        let mut menu = Menu::new(items, 0.0, 0.0, false, screen, text);
        menu.dark = self.ui.dark;
        let (x, y) = ((self.corner.0 - origin.0) as f32 / k, (self.corner.1 - origin.1) as f32 / k);
        menu.lay_over(now, x + m.right, y + m.middle);
        self.menu = Popup::show(menu, origin, screen, k);
        if self.menu.is_none() {
            self.ui.chosen(None);
        }
    }
}

/// The shadow of a window of this size, in pixels, and how far it reaches beyond that. It is the one of the finder.
fn shade(size: (i32, i32), k: f32) -> (Canvas, i32) {
    let (blur, down, strength) = SHADOW;
    let margin = ((blur * 1.5 + down) * k).ceil() as i32;
    let mut c = Canvas::new(size.0 + 2 * margin, size.1 + 2 * margin);
    c.shadow(Rect::new(margin as f32, margin as f32, size.0 as f32, size.1 as f32), RADIUS * k, blur * k, down * k, strength);
    (c, margin)
}

/// What the menus of the bar have while this window is in front.
pub fn menu(part: Part) -> Vec<Item<Command>> {
    let close = || Item::new(t("Закрыть окно", "Close Window"), Command::CloseBarSettings).hint("Alt+F4");
    match part {
        Part::App => vec![Item::new(t("Настройки Orchard…", "Orchard Settings…"), super::settings_file()), Item::separator(), close()],
        Part::File => vec![close()],
        Part::Window => vec![Item::dead(t("Убрать в Dock", "Minimize")), Item::dead(t("Изменить масштаб", "Zoom"))],
        _ => vec![Item::dead(t("Нет действий", "Nothing to Do"))],
    }
}

impl Desk {
    fn facts(&self) -> Facts {
        let s = &self.snapshot;
        Facts { battery: s.battery.is_some(), sound: s.volume.is_some(), net: s.net }
    }

    /// Opens the window, or brings it to the front when it is somewhere behind the others.
    pub(super) fn open_prefs(&mut self) {
        self.close_menu();
        if let Some(o) = self.prefs.open.as_ref().filter(|o| !o.closing) {
            return o.layer.take_keyboard();
        }
        self.prefs.open = self.new_prefs().ok();
        self.displays.prefs = self.displays.here();
    }

    /// The glass of the window for its place on this display.
    fn prefs_base(&mut self, ui: &Window, corner: (i32, i32)) -> Base {
        let at = ((corner.0 - self.origin.0) as f32, (corner.1 - self.origin.1) as f32);
        Base::new(ui, &self.backdrop, at, self.k, &mut self.text)
    }

    /// The window was let go on another display: from now on it has as many pixels as belong there.
    fn move_prefs(&mut self) {
        let Some(o) = &self.prefs.open else { return };
        let middle = (o.corner.0 + o.canvas.w / 2, o.corner.1 + o.canvas.h / 2);
        let to = crate::ui::displays::nearest(&self.displays.list(), middle);
        if to != self.displays.prefs {
            self.displays.prefs = to;
            self.turn_to(to);
            let k = self.k;
            let Some(o) = &mut self.prefs.open else { return };
            let size = o.ui.size();
            let (w, h) = ((size.0 * k).round() as i32, (size.1 * k).round() as i32);
            let (c, margin) = shade((w, h), k);
            (o.canvas, o.margin, o.stale) = (Canvas::new(w, h), margin, true);
            o.shadow.show(&c, o.corner.0 - margin, o.corner.1 - margin);
        }
    }

    fn new_prefs(&mut self) -> windows::core::Result<Open> {
        let k = self.k;
        let (top, bottom) = (bar::HEIGHT + 8.0, self.floor() - 8.0);
        let ui = Window::new(self.settings.bar, self.facts(), self.snapshot.dark, bottom - top, &mut self.text);
        let size = ui.size();
        let px = |v: f32| (v * k).round() as i32;
        let (w, h) = (px(size.0), px(size.1));
        let middle = (self.origin.0 + (self.screen.0 - w) / 2, self.origin.1 + px((top + bottom - size.1) * 0.5));
        // It comes where it was asked for, and not where it was closed on another display.
        let corner = self.prefs.corner.filter(|c| self.display().has((c.0 + w / 2, c.1))).unwrap_or(middle);
        let mut shadow = Layer::among_others(w!("Orchard Shadow"))?;
        shadow.let_clicks_through();
        let mut layer = Layer::application(&HSTRING::from(t("Строка меню", "Menu Bar")), &shadow)?;
        let base = self.prefs_base(&ui, corner);
        let (c, margin) = shade((w, h), k);
        shadow.set_alpha(0);
        layer.set_alpha(0);
        shadow.show(&c, corner.0 - margin, corner.1 - margin);
        let mut canvas = Canvas::new(w, h);
        let mut o = Open { ui, layer, shadow, margin, base, stale: false, corner, grab: None, menu: None, loose: 0.0, shown: Ramp::at(0.0), closing: false, asks: 30, canvas: Canvas::new(1, 1) };
        o.ui.paint(&mut canvas, &mut self.text, &mut o.base, k);
        o.canvas = canvas;
        o.layer.show(&o.canvas, corner.0, corner.1);
        o.layer.take_keyboard();
        Ok(o)
    }

    /// Moves the window on. Returns whether another frame is needed.
    pub(super) fn run_prefs(&mut self, at: (f32, f32), dt: f32) -> bool {
        let (k, facts, dark) = (self.k, self.facts(), self.snapshot.dark);
        let pointer = cursor();
        let under = self.displays.list()[self.displays.at_pointer()];
        let Some(o) = &mut self.prefs.open else { return false };
        let fades = o.shown.step(!o.closing, FADE, dt);
        if o.closing && o.shown.even() == 0.0 {
            o.hand_over();
            self.prefs.open = None;
            return true;
        }
        let active = o.is_active();
        if active {
            o.asks = 0;
        } else if o.asks > 0 && !o.closing {
            o.asks -= 1;
            o.layer.take_keyboard();
        }
        o.ui.set_active(active || o.menu.is_some());
        o.ui.set_facts(facts, dark);
        if fades || o.stale {
            let there = o.shown.value();
            o.layer.set_alpha((there * 255.0) as u8);
            o.shadow.set_alpha((there * 255.0) as u8);
        }
        let mut changed = false;
        if let Some(m) = &mut o.menu {
            if let Some(c) = m.step(at, dt, &mut self.text) {
                changed = o.ui.chosen(Some(c));
            }
            if m.gone() {
                o.menu = None;
                o.ui.chosen(None);
            }
        } else if !o.closing {
            let over = unsafe { WindowFromPoint(POINT { x: pointer.0, y: pointer.1 }) } == o.layer.hwnd;
            o.ui.point(over.then(|| o.point(pointer, k)));
        }
        // It can be let go where nobody tells, while something else has the mouse. The message for an ordinary click may
        // only be a little late.
        o.loose = if o.ui.is_pressed() && !held(VK_LBUTTON) { o.loose + dt } else { 0.0 };
        if o.loose > 0.3 {
            o.grab = None;
            o.ui.release(None);
        }
        if let Some((dx, dy)) = o.grab {
            // The title stays below the bar and in reach, on whichever display it is.
            let to = (pointer.0 - dx, (pointer.1 - dy).max(under.origin.1 + (bar::HEIGHT * under.k) as i32));
            if to != o.corner {
                o.corner = to;
                o.place();
            }
        }
        let new = std::mem::take(&mut o.stale);
        if new {
            let at = ((o.corner.0 - self.origin.0) as f32, (o.corner.1 - self.origin.1) as f32);
            o.base = Base::new(&o.ui, &self.backdrop, at, k, &mut self.text);
        }
        let moved = o.ui.step(dt) | new;
        if moved {
            o.ui.paint(&mut o.canvas, &mut self.text, &mut o.base, k);
            o.layer.show(&o.canvas, o.corner.0, o.corner.1);
        }
        let busy = moved || fades || o.asks > 0 || o.menu.is_some() || o.grab.is_some() || o.ui.is_hot();
        if changed {
            self.take_prefs();
        }
        busy || changed
    }

    pub(super) fn on_prefs(&mut self, input: Input, pointer: (i32, i32)) {
        let (k, origin, screen) = (self.k, self.origin, self.points());
        let Some(o) = self.prefs.open.as_mut().filter(|o| !o.closing) else { return };
        let at = o.point(pointer, k);
        let act = match input {
            // With its menu open a click next to that only closes it.
            Input::LeftDown if o.menu.is_none() => {
                unsafe { SetCapture(o.layer.hwnd) };
                o.ui.press(at.0, at.1)
            }
            Input::LeftUp => {
                drag::release();
                o.grab = None;
                o.ui.release(Some(at))
            }
            _ => None,
        };
        match act {
            Some(Act::Grab) => o.grab = Some((pointer.0 - o.corner.0, pointer.1 - o.corner.1)),
            Some(Act::Open(m)) => o.open_menu(m, origin, screen, k, &mut self.text),
            Some(Act::Close) => self.prefs.close(),
            Some(Act::Changed) => self.take_prefs(),
            None => {}
        }
        if input == Input::LeftUp {
            self.move_prefs();
        }
    }

    pub(super) fn prefs_key(&mut self, vk: u16, mods: Mods) {
        let Some(o) = self.prefs.open.as_mut().filter(|o| !o.closing) else { return };
        let vk = VIRTUAL_KEY(vk);
        if let Some(m) = &mut o.menu {
            let key = [(VK_UP, Key::Up), (VK_DOWN, Key::Down), (VK_RETURN, Key::Enter), (VK_ESCAPE, Key::Escape)].into_iter().find(|k| k.0 == vk);
            if let Some(c) = key.and_then(|k| m.key(k.1, &mut self.text))
                && o.ui.chosen(Some(c))
            {
                self.take_prefs();
            }
            return;
        }
        match vk {
            VK_F4 if mods.alt => self.prefs.close(),
            VK_W if mods.ctrl && !mods.alt => self.prefs.close(),
            VK_ESCAPE | VK_RETURN => {
                // Without a sheet Escape does nothing, as in the System Settings.
                o.ui.close_sheet();
            }
            _ => {}
        }
    }

    /// Does what was chosen and has it written down.
    fn take_prefs(&mut self) {
        if let Some(new) = self.prefs.open.as_ref().map(|o| o.ui.prefs) {
            self.adopt_prefs(new);
        }
    }

    /// The same for what was chosen somewhere else.
    pub(super) fn adopt_prefs(&mut self, new: Prefs) {
        let old = std::mem::replace(&mut self.settings.bar, new);
        if let Some(o) = self.prefs.open.as_mut().filter(|o| o.ui.prefs != new) {
            (o.ui.prefs, o.stale) = (new, true);
        }
        self.prefs.pen.write(new.changes(&old));
        self.follow_prefs();
        if old.hide.on_desktop() != new.hide.on_desktop() {
            self.reserve();
        }
    }

    /// The bars as the settings want them.
    pub(super) fn follow_prefs(&mut self) {
        let p = self.settings.bar;
        full::listen_on_desktop(p.hide.on_desktop() || self.settings.dock_hide);
        self.each_bar(|d| {
            (d.bar.signs, d.bar.clock) = (p.signs, p.clock);
            // One that is hidden over the desktop finds out what is under it when it comes.
            if !p.hide.on_desktop() || p.ground || !d.bar_drawer.gone() {
                d.bar.grounded = p.ground;
            }
            d.rearrange_bar();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::window;
    use super::*;

    /// Neither of the windows is ever shown.
    #[test]
    fn the_shadow_stays_right_behind_its_window() {
        window::register();
        let mut shadow = Layer::among_others(w!("Orchard Test")).unwrap();
        shadow.let_clicks_through();
        let layer = Layer::application(&HSTRING::from("Orchard Test"), &shadow).unwrap();
        let ex = |l: &Layer| WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(l.hwnd, GWL_EXSTYLE) } as u32);
        assert!(!ex(&layer).contains(WS_EX_TOPMOST) && !ex(&shadow).contains(WS_EX_TOPMOST) && ex(&layer).contains(WS_EX_APPWINDOW));
        assert!(ex(&shadow).contains(WS_EX_TRANSPARENT) && !ex(&layer).contains(WS_EX_NOACTIVATE));
        // Windows may put something invisible of its own between them, but no other window gets there.
        let next = |l: &Layer| std::iter::successors(Some(l.hwnd), |h| unsafe { GetWindow(*h, GW_HWNDNEXT) }.ok()).skip(1).find(|h| super::super::apps::class_of(*h) != "IME");
        let others: Vec<Layer> = (0..3).map(|_| Layer::among_others(w!("Orchard Test")).unwrap()).collect();
        let _ = unsafe { SetWindowPos(layer.hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        assert_eq!(next(&layer), Some(shadow.hwnd));
        let _ = unsafe { SetWindowPos(others[1].hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        assert_eq!(next(&layer), Some(shadow.hwnd));
        assert!([layer.hwnd, shadow.hwnd].iter().all(|h| !unsafe { IsWindowVisible(*h) }.as_bool()));
        shadow.hide();
    }

    #[test]
    fn it_gets_dark_together_with_windows() {
        use crate::win::displays::tests::{MAIN, Stand, turn};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        s.desk.open_prefs();
        s.settle((1000, 1000));
        let light = |s: &Stand| {
            let c = &s.desk.prefs.open.as_ref().unwrap().canvas;
            c.px[(c.h / 2 * c.w + c.w / 2) as usize][1]
        };
        let bright = light(&s);
        let now = super::super::Snapshot { dark: true, ..s.desk.snapshot.clone() };
        s.desk.take_snapshot(now);
        s.desk.frame((1000, 1000), 0.01);
        assert!(bright > 200 && light(&s) < 80, "{bright} {}", light(&s));
    }

    #[test]
    fn closing_it_does_not_end_orchard() {
        window::register();
        window::take_events();
        let shadow = Layer::among_others(w!("Orchard Test")).unwrap();
        let layer = Layer::application(&HSTRING::from("Orchard Test"), &shadow).unwrap();
        let close = |h: HWND| unsafe { SendMessageW(h, WM_CLOSE, None, None) };
        close(layer.hwnd);
        assert_eq!(window::take_events(), [window::Event::Close(layer.id())]);
        close(shadow.hwnd);
        assert_eq!(window::take_events(), [window::Event::Quit], "that is how another Orchard ends this one");
    }

    #[test]
    fn the_shadow_is_only_outside() {
        let (c, m) = shade((300, 200), 1.0);
        let at = |x: i32, y: i32| c.px[(y * c.w + x) as usize][3];
        assert!(at(m + 150, m + 100) == 0 && at(m + 150, m + 203) > 30 && at(0, 0) == 0 && at(m + 150, c.h - 1) < 6);
    }
}
