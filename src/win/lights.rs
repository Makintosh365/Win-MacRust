//! The three buttons in the menu bar at work: they close the window in front, put it into the Dock and give it more room.
//! Nothing is changed about the windows of other programs themselves.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::WindowFromPoint;

use super::config::Buttons;
use super::finder::tiles::Tiles;
use super::window::Input;
use super::{Desk, actions, apps, cursor, finder, full, held, snap, split};
use crate::ui::bar::Part;
use crate::ui::finder::{Command as Own, GREEN_LINGER};
use crate::ui::full::{Choice, Group};
use crate::ui::lights::Lights;

#[derive(Default)]
pub struct Host {
    /// The menu under the green button, and the window it is for.
    menu: Option<(Tiles, isize)>,
    /// What was chosen there. It is done once that menu is gone (scenes 96 and 97).
    then: Option<(Choice, isize)>,
    /// How long the pointer has been on the green button; nothing after a click, until it has been away.
    rest: Option<f32>,
}

impl Host {
    /// Takes the menu away at once.
    pub fn clear(&mut self) -> bool {
        self.rest = None;
        self.menu.take().is_some()
    }
}

impl Desk {
    /// What the buttons can do now. With all windows at a glance none of them is in front.
    fn lights_now(&self) -> Lights {
        if self.mission.is_some() { Lights::default() } else { self.snapshot.lights }
    }

    pub(super) fn show_lights(&mut self) {
        // Those of a bar that is not in use are all grey, as for a window that is not in front.
        let new = (self.settings.window_buttons == Buttons::Bar).then(|| if self.displays.is_used() { self.lights_now() } else { Lights::default() });
        if self.bar.lights != new {
            let other = self.bar.lights.is_some() != new.is_some();
            self.bar.lights = new;
            if other { self.rearrange_bar() } else { self.bar_dirty = true }
        }
    }

    /// Follows the pointer over the buttons. Returns whether another frame is needed.
    pub(super) fn run_lights(&mut self, at: (f32, f32), dt: f32) -> bool {
        self.show_lights();
        let (x, y) = cursor();
        let on_bar = !self.bar_drawer.gone() && unsafe { WindowFromPoint(POINT { x, y }) } == self.bar_layer.hwnd;
        self.bar_dirty |= self.bar.point(on_bar.then_some(at));
        if !held(VK_LBUTTON) && self.bar.press(None).is_some() {
            // It was let go somewhere else.
            self.bar_dirty = true;
        }
        let green = on_bar && self.bar.hit(at.0, at.1).is_some_and(|h| h.0 == Part::Zoom);
        let free = self.menu.is_none() && self.center.is_none() && self.lights.menu.is_none() && self.lights.then.is_none();
        let l = self.lights_now();
        match &mut self.lights.rest {
            r if !green => *r = Some(0.0),
            Some(t) if free && l.zoom && !l.full && !held(VK_LBUTTON) => {
                *t += dt;
                if *t > GREEN_LINGER {
                    self.lights.rest = None;
                    self.open_tiles();
                }
            }
            _ => {}
        }
        self.run_tiles(at, dt) | self.bar.is_hot()
    }

    fn open_tiles(&mut self) {
        if split::is_half(self.snapshot.front_window) {
            return;
        }
        let Some(button) = self.bar.light_rect(Part::Zoom) else { return };
        let points = self.points();
        self.lights.menu = Tiles::open(button, self.origin, points, self.k, self.snapshot.dark).map(|t| (t, self.snapshot.front_window));
    }

    fn run_tiles(&mut self, at: (f32, f32), dt: f32) -> bool {
        if let Some((menu, window)) = &mut self.lights.menu {
            // It was for that window.
            if *window != self.snapshot.front_window {
                menu.close();
            }
            if let Some(c) = menu.step(at, dt, &mut self.text) {
                self.lights.then = Some((c, *window));
            }
            if menu.gone() {
                self.lights.menu = None;
            }
            return true;
        }
        if let Some((choice, window)) = self.lights.then.take() {
            self.give_place(window, choice);
        }
        false
    }

    /// The mouse on the menu under the green button. Returns whether that is where it was.
    pub(super) fn on_tiles(&mut self, window: isize, input: Input, at: (f32, f32)) -> bool {
        let Some((menu, for_window)) = self.lights.menu.as_mut().filter(|m| m.0.owns(window)) else { return false };
        if input == Input::LeftUp
            && let Some(c) = menu.click(at)
        {
            self.lights.then = Some((c, *for_window));
        }
        true
    }

    /// The mouse on one of the buttons.
    pub(super) fn on_light(&mut self, input: Input, part: Part) {
        match input {
            Input::LeftDown => {
                self.close_menu();
                self.bar.press(Some(part));
                self.lights.rest = None;
                if let (Part::Minimize, Some(g)) = (part, &self.genie) {
                    g.send(super::genie::Ask::Ready(self.snapshot.front_window, true));
                }
            }
            Input::LeftUp => {
                if self.bar.press(None) == Some(part) {
                    if let Some((m, _)) = &mut self.lights.menu {
                        m.close();
                    }
                    self.do_light(part);
                }
            }
            _ => return,
        }
        self.bar_dirty = true;
    }

    fn do_light(&mut self, part: Part) {
        let w = self.snapshot.front_window;
        match part {
            Part::Close => actions::close(&[w]),
            Part::Minimize => self.put_away(&[w]),
            // One of the two in Split View goes back from there.
            _ if split::leave(w) => {}
            // There is no other way out of full screen that all programs know.
            _ if self.snapshot.lights.full && !finder::is_own(w) => actions::press(actions::FULL),
            _ => match self.finder.as_ref().filter(|_| finder::is_own(w)) {
                Some(f) => f.run(Own::FullScreen),
                None if snap::put(w, None) => {}
                None => actions::zoom(w),
            },
        }
    }

    /// Does what was chosen under the green button.
    fn give_place(&mut self, w: isize, choice: Choice) {
        if let Some(f) = self.finder.as_ref().filter(|_| finder::is_own(w)) {
            return f.choose(choice);
        }
        give(w, choice);
    }
}

/// Gives a window of another program the place that was chosen for it.
pub fn give(w: isize, choice: Choice) {
    match choice {
        Choice::Tile(t) => {
            if !snap::put(w, Some(t)) {
                actions::zoom(w);
            }
        }
        Choice::Group(g) => arrange(w, g),
        Choice::Full if !full::is_stage(w) => actions::press(actions::FULL),
        Choice::Full => {}
        Choice::Split(side) => {
            split::begin(w, side);
        }
    }
}

/// Puts a window and those that lie right behind it on the same display next to each other.
fn arrange(first: isize, g: Group) {
    let display = |w: isize| unsafe { MonitorFromWindow(HWND(w as *mut _), MONITOR_DEFAULTTONEAREST) };
    let here = display(first);
    let others = apps::stacked(false).into_iter().filter(|w| w.hwnd != first && !w.minimized && display(w.hwnd) == here);
    let fits = |w: &isize| !finder::is_own(*w) && snap::can_be_tiled(*w) && apps::lights_of(HWND(*w as *mut _), false).zoom;
    let all = std::iter::once(first).chain(others.map(|w| w.hwnd).filter(fits));
    for (w, tile) in all.zip(g.tiles()) {
        snap::put(w, Some(*tile));
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetShellWindow};

    use super::*;

    #[test]
    fn the_desktop_cannot_be_closed() {
        assert_eq!(apps::lights_of(unsafe { GetShellWindow() }, false), Lights::default());
        assert_eq!(apps::lights_of(HWND::default(), false), Lights::default());
    }

    #[test]
    #[ignore = "says what is on this computer"]
    fn what_can_be_done_with_the_windows() {
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        for w in apps::stacked(false) {
            let h = HWND(w.hwnd as *mut _);
            // Classes and not titles: those are nobody's business.
            println!("{:<34} {:?}{}", apps::class_of(h), apps::lights_of(h, false), if w.hwnd == front { "  in front" } else { "" });
        }
    }
}
