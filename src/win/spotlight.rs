//! Spotlight on Windows: its window, the only one of Orchard that takes the keyboard, and what comes of its keys.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};
use windows::core::w;

use super::keys::{Combo, HotKey};
use super::search::{Ask, Found};
use super::window::{self, Event, Input, Layer, Mods};
use super::{Desk, actions, held};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::Backdrop;
use crate::ui::bar::Part;
use crate::ui::deeds::Task;
use crate::ui::spotlight::{Act, BLUR, Held, Key, Library, Panes, Spotlight, View};

/// The number of the key that opens it.
const HOT: i32 = 1;

/// Everything about Spotlight that stays while it is closed.
pub struct Host {
    open: Option<Open>,
    library: Arc<Library>,
    ask: Sender<Ask>,
    /// The number of the last question about files.
    asked: u64,
    /// What the icons of the programs were last asked for.
    look: Option<(f32, bool)>,
    /// `None` when another program has it: then only the mouse opens Spotlight.
    _key: Option<HotKey>,
}

struct Open {
    ui: Spotlight,
    layer: Layer,
    panes: Panes,
    canvas: Canvas,
    /// The window that had the keyboard before.
    before: HWND,
    /// Whether that filled the screen.
    full: bool,
    /// Whether it has got the keyboard, and how often it has asked for it.
    focused: bool,
    asked: u8,
    buttons: (bool, bool),
    /// How often something of Orchard had been pressed when that was looked at last.
    presses: u32,
    /// How much had been copied when that was looked at last.
    copies: u64,
}

/// Windows may need a moment before it hands over the keyboard, but it can also refuse to.
const PATIENCE: u8 = 30;

impl Host {
    pub fn new(ask: Sender<Ask>, window: HWND, key: Option<Combo>) -> Host {
        Host { open: None, library: Arc::default(), ask, asked: 0, look: None, _key: key.and_then(|k| HotKey::new(window, HOT, k)) }
    }

    /// Input wakes us immediately. Keep a fallback for clicks outside our
    /// windows, which may not activate another application.
    pub fn wait_ms(&self, until_clock: u32) -> u32 {
        if self.open.is_some() { until_clock.min(50) } else { until_clock }
    }

    pub fn waited(&mut self, seconds: f32) {
        if let Some(o) = &mut self.open {
            o.ui.waited(seconds);
        }
    }

    /// While it is open: whether what lies behind it fills the screen.
    pub fn over_fullscreen(&self) -> Option<bool> {
        self.open.as_ref().map(|o| o.full)
    }

    pub fn owns(&self, window: isize) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.id() == window)
    }

    /// Takes it off the screen at once.
    pub fn drop_now(&mut self) -> bool {
        self.open.take().is_some()
    }

    /// Has the icons made for this scale and theme, if they are not yet.
    pub fn look(&mut self, k: f32, dark: bool) {
        if self.look.replace((k, dark)) != Some((k, dark)) {
            let _ = self.ask.send(Ask::Programs(k, dark));
        }
    }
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

impl Drop for Open {
    fn drop(&mut self) {
        self.give_back();
    }
}

impl Desk {
    /// Opens it with a view, changes to that view, or closes it when that is what is there already.
    pub(super) fn toggle_spotlight(&mut self, view: View) {
        match &mut self.spotlight.open {
            Some(o) if !o.ui.is_closing() && view != View::All && o.ui.view() != view => {
                o.ui.set_view(view);
                self.act_on_spotlight();
            }
            Some(o) if !o.ui.is_closing() => self.close_spotlight(true),
            _ => self.open_spotlight(view),
        }
    }

    fn open_spotlight(&mut self, view: View) {
        self.clear_the_screen();
        let k = self.k;
        let mut ui = Spotlight::new(View::All, self.spotlight.library.clone(), self.points(), self.floor(), self.spotlight.asked);
        let clips = self.deeds.clips.as_ref();
        let copies = clips.map_or(0, |c| c.version());
        ui.equip(self.settings.actions, clips.map(|c| Arc::new(c.shown())), self.state_of_things());
        ui.set_view(view);
        let win = ui.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let (x, y) = self.corner(win);
        let shot = window::capture(x, y, w, h);
        let panes = Panes::new(&Backdrop::new(w as usize, h as usize, &shot, BLUR * k), self.snapshot.dark, w, h);
        let before = unsafe { GetForegroundWindow() };
        let Ok(layer) = Layer::with_keyboard(w!("Orchard Spotlight")) else { return };
        let buttons = (held(VK_LBUTTON), held(VK_RBUTTON));
        let full = super::full::stage_on(self.display().id) != 0;
        self.spotlight.open = Some(Open { ui, layer, panes, canvas: Canvas::new(w, h), before, full, focused: false, asked: 0, buttons, presses: window::presses().0, copies });
        self.displays.spotlight = self.displays.here();
        // Others may have changed since whether notifications are held back.
        self.ask_control(super::controls::Ask::Look);
        if view == View::All {
            self.bar.open = Some(Part::Search);
            self.bar_dirty = true;
        }
        self.act_on_spotlight();
    }

    /// Lets it fade away. Whoever had the keyboard gets it back at once with `give_back`, else only when nothing that
    /// was opened has taken it until then.
    pub(super) fn close_spotlight(&mut self, give_back: bool) {
        let Some(o) = self.spotlight.open.as_mut().filter(|o| !o.ui.is_closing()) else { return };
        o.ui.close();
        o.layer.let_clicks_through();
        if give_back {
            o.give_back();
        }
        if self.bar.open == Some(Part::Search) {
            self.bar.open = None;
            self.bar_dirty = true;
        }
        // Until the next time there may be new programs, and others that are used more.
        if let Some((k, dark)) = self.spotlight.look {
            let _ = self.spotlight.ask.send(Ask::Programs(k, dark));
        }
    }

    /// Returns whether another frame is needed without waiting for input.
    pub(super) fn run_spotlight(&mut self, at: (f32, f32), dt: f32) -> bool {
        if self.spotlight.open.is_none() {
            return false;
        }
        let (k, corner, state) = (self.k, self.origin, self.state_of_things());
        let copied = self.deeds.clips.as_ref().map(|c| (c.version(), c));
        let Some(o) = &mut self.spotlight.open else { return false };
        if let Some((version, clips)) = copied.filter(|c| c.0 != o.copies) {
            o.copies = version;
            o.ui.set_clips(Arc::new(clips.shown()));
        }
        let now = (held(VK_LBUTTON), held(VK_RBUTTON));
        o.ui.set_state(state);
        o.ui.point(at.0, at.1, now.0, &mut self.text);
        o.ui.arrange(&mut self.text);
        // Getting ready took longer than a frame, but the first one is an ordinary one.
        let painted = o.ui.step(if o.asked > 0 || o.focused { dt } else { dt.min(0.007) });
        if painted {
            let (win, rows) = (o.ui.window(), o.ui.rows(k).min(o.canvas.h));
            let (x, y) = ((win.x * k).round() as i32 + corner.0, (win.y * k).round() as i32 + corner.1);
            let changed = o.ui.paint_update(&mut o.canvas, &mut self.text, &o.panes, k);
            if changed < rows {
                o.layer.show_changed(&o.canvas, x, y, 0, changed);
            } else {
                o.layer.show_rows(&o.canvas, x, y, 0, rows);
            }
        }
        if o.ui.gone() {
            self.spotlight.open = None;
            return true;
        }
        o.focused |= unsafe { GetForegroundWindow() } == o.layer.hwnd;
        if !o.focused && o.asked < PATIENCE {
            o.asked += 1;
            o.layer.take_keyboard();
        }
        // A tap can be over before anybody looks at the button. On other windows it takes the keyboard away, which is told.
        let (presses, on) = window::presses();
        let tapped = std::mem::replace(&mut o.presses, presses) != presses && on != o.layer.id();
        let clicked = tapped || now.0 && !o.buttons.0 || now.1 && !o.buttons.1;
        o.buttons = now;
        // The two things that open it also close it, each by itself.
        let inside = o.ui.inside(at.0, at.1);
        let own = clicked && (self.bar_hit(at).is_some_and(|h| h.0 == Part::Search) || self.dock_key(at) == Some(super::APPS));
        let Some(o) = &mut self.spotlight.open else { return false };
        // Without the keyboard it is not told about Escape.
        if clicked && !inside && !own || !o.focused && held(VK_ESCAPE) {
            self.close_spotlight(true);
        } else if o.ui.has_acts() {
            self.act_on_spotlight();
        } else {
            if painted || !o.focused || now.0 || now.1 { return true; }
            if inside { window::watch_leave(o.layer.hwnd, true); }
            return false;
        }
        true
    }

    pub(super) fn on_spotlight(&mut self, input: Input, at: (f32, f32)) {
        let Some(o) = &mut self.spotlight.open else { return };
        match input {
            Input::LeftDown => o.ui.press(at.0, at.1, held(VK_SHIFT), &mut self.text),
            Input::LeftUp => o.ui.release(at.0, at.1, Held { ctrl: held(VK_CONTROL), shift: held(VK_SHIFT) }, &mut self.text),
            _ => return,
        }
        self.act_on_spotlight();
    }

    /// What only this window is told about.
    pub(super) fn spotlight_event(&mut self, e: Event) {
        if e == Event::HotKey(HOT) {
            return self.toggle_spotlight(View::All);
        }
        let Some(o) = &mut self.spotlight.open else { return };
        match e {
            Event::Char(c) => o.ui.insert(c.encode_utf8(&mut [0; 4])),
            Event::Scroll(window, notches) if window == o.layer.id() => o.ui.wheel(notches),
            Event::Key(vk, mods) => {
                if mods.alt && !mods.ctrl {
                    if vk == VK_F4.0 {
                        self.close_spotlight(true);
                    }
                    return;
                }
                // Ctrl and Alt together write letters on some keyboards.
                let held = Held { ctrl: mods.ctrl && !mods.alt, shift: mods.shift };
                if held.ctrl && vk == b'V' as u16 || held.shift && vk == VK_INSERT.0 {
                    if let Some(text) = clipboard() {
                        o.ui.insert(&text);
                    }
                } else if let Some(key) = key_of(vk, held) {
                    o.ui.key(key, held);
                }
            }
            // The user has gone to another window: nothing is to be given back.
            Event::Unfocused(window) if window == o.layer.id() && o.focused => return self.close_spotlight(false),
            _ => return,
        }
        self.act_on_spotlight();
    }

    pub(super) fn spotlight_news(&mut self, found: Found) {
        match found {
            Found::Library(l) => {
                self.spotlight.library = l.clone();
                if let Some(o) = &mut self.spotlight.open {
                    o.ui.set_library(l);
                }
            }
            Found::Files(number, files) => {
                if let Some(o) = &mut self.spotlight.open {
                    o.ui.take(number, files);
                }
            }
        }
    }

    /// Does what the panel has asked for.
    fn act_on_spotlight(&mut self) {
        let Some(o) = &mut self.spotlight.open else { return };
        self.spotlight.asked = o.ui.asked();
        let (acts, window, before) = (o.ui.acts(), o.layer.hwnd, o.before);
        let mut opened = false;
        for act in acts {
            // What opens a window of its own keeps the keyboard.
            opened |= matches!(act, Act::App { .. } | Act::Page(_) | Act::File(_) | Act::Reveal(_) | Act::Do(Task::Mail { .. } | Task::Run(_) | Task::Restart | Task::ShutDown | Task::EmptyBin));
            match act {
                Act::Find(number, text) => {
                    let _ = self.spotlight.ask.send(Ask::Files(number, text));
                }
                Act::Copy(text) => set_clipboard(window, &text),
                Act::Do(task) => self.do_task(task),
                Act::Clip(id) => self.paste_clip(id, before),
                Act::Page(uri) => actions::open(uri),
                // Folders open where the user wants them to.
                Act::File(path) => match self.finder.as_ref().filter(|_| std::path::Path::new(&path).is_dir()) {
                    Some(f) => f.open(Some(path.into())),
                    None => actions::open(path),
                },
                Act::Reveal(path) => match &self.finder {
                    Some(f) => f.show(path.into()),
                    None => actions::show_in_folder(&path),
                },
                // What already runs comes to the front, as from the Dock.
                Act::App { id, .. } if !self.windows_of(&id).is_empty() || self.pins.iter().any(|p| p.id == id) => self.open_tile(&id),
                Act::App { target, .. } => actions::open(format!("shell:AppsFolder\\{target}")),
                Act::Close => self.close_spotlight(!opened),
            }
        }
    }
}

pub(super) fn key_of(vk: u16, held: Held) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_BACK => Key::Backspace,
        VK_DELETE if held.shift => Key::Cut,
        VK_DELETE => Key::Delete,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_INSERT if held.ctrl => Key::Copy,
        VK_A if held.ctrl => Key::SelectAll,
        VK_C if held.ctrl => Key::Copy,
        VK_X if held.ctrl => Key::Cut,
        VK_1 | VK_NUMPAD1 if held.ctrl => Key::View(View::Apps),
        VK_2 | VK_NUMPAD2 if held.ctrl => Key::View(View::Files),
        VK_3 | VK_NUMPAD3 if held.ctrl => Key::View(View::Actions),
        VK_4 | VK_NUMPAD4 if held.ctrl => Key::View(View::Clips),
        _ => return None,
    })
}

/// The text on the clipboard. The program that it is from may have to write it down only now, and it may hang: nobody here
/// waits for that.
pub(super) fn clipboard() -> Option<String> {
    let (send, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || drop(send.send(on_clipboard())));
    read.recv_timeout(std::time::Duration::from_millis(250)).ok().flatten()
}

fn on_clipboard() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let read = || {
            let handle = windows::Win32::Foundation::HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
            let from = GlobalLock(handle) as *const u16;
            if from.is_null() {
                return None;
            }
            // Whole books are on the clipboard sometimes; the field takes only the beginning anyway.
            let most = (GlobalSize(handle) / 2).min(4096);
            let all = std::slice::from_raw_parts(from, most);
            let text = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(most)]);
            let _ = GlobalUnlock(handle);
            Some(text)
        };
        let text = read();
        let _ = CloseClipboard();
        text
    }
}

pub(super) fn set_clipboard(window: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(Some(window)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let to = GlobalLock(memory) as *mut u16;
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), to, wide.len());
                let _ = GlobalUnlock(memory);
                // From here on it belongs to Windows.
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Which keys were held when another one was pressed.
pub fn mods() -> Mods {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    Mods { ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_only_commands_with_ctrl() {
        let (none, ctrl, shift) = (Held::default(), Held { ctrl: true, shift: false }, Held { ctrl: false, shift: true });
        assert_eq!(key_of(VK_A.0, none), None);
        assert_eq!(key_of(VK_A.0, ctrl), Some(Key::SelectAll));
        assert_eq!(key_of(VK_1.0, ctrl), Some(Key::View(View::Apps)));
        assert_eq!(key_of(VK_1.0, none), None);
        assert_eq!((key_of(VK_DELETE.0, none), key_of(VK_DELETE.0, shift)), (Some(Key::Delete), Some(Key::Cut)));
    }

    #[test]
    fn a_focused_search_stops_requesting_frames_between_caret_changes() {
        use crate::win::displays::tests::{MAIN, Stand, turn};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let desk = &mut s.desk;
        assert_eq!(desk.spotlight.wait_ms(720), 720);
        desk.toggle_spotlight(View::All);
        // The test window is never shown and cannot take the real keyboard.
        desk.spotlight.open.as_mut().unwrap().focused = true;
        let at = (500.0, 400.0);
        assert!((0..120).any(|_| !desk.run_spotlight(at, 0.02)));
        assert_eq!((desk.spotlight.wait_ms(720), desk.spotlight.wait_ms(15)), (50, 15));
        desk.spotlight.waited(0.53);
        assert!(desk.run_spotlight(at, 0.001), "blink");
        assert!((0..4).any(|_| !desk.run_spotlight(at, 0.001)));
        desk.spotlight.open.as_mut().unwrap().ui.insert("про");
        assert!(desk.run_spotlight(at, 0.007), "typing wakes it up");
        desk.close_spotlight(false);
        assert!((0..80).any(|_| !desk.run_spotlight(at, 0.02)));
        assert_eq!(desk.spotlight.wait_ms(720), 720);
    }

    #[test]
    fn a_tap_next_to_it_that_is_shorter_than_a_frame_closes_it() {
        use crate::win::displays::tests::{MAIN, Stand, turn};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN], |_| {});
        let is_open = |s: &Stand| s.desk.spotlight.open.as_ref().is_some_and(|o| !o.ui.is_closing());
        // What Windows tells of a tap: both halves of it are there before the next frame.
        let tap = |s: &mut Stand, h: HWND, (x, y): (i32, i32)| {
            for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                unsafe { SendMessageW(h, m, Some(WPARAM(0)), Some(LPARAM((y << 16 | x) as isize))) };
            }
            window::take_events().into_iter().for_each(|e| s.desk.handle(e));
            s.desk.frame((MAIN.origin.0 + x, MAIN.origin.1 + y), 0.007);
        };
        window::take_events();
        s.desk.toggle_spotlight(View::All);
        s.desk.frame((1000, 1000), 0.007);
        let (own, bar) = (s.desk.spotlight.open.as_ref().unwrap().layer.hwnd, s.desk.bar_layer.hwnd);
        tap(&mut s, own, (80, 40));
        assert!(is_open(&s), "a tap on it is none next to it");
        // Between the menus and the signs there is nothing that would close it by itself.
        tap(&mut s, bar, (MAIN.size.0 / 2, 10));
        assert!(!is_open(&s));
        s.settle((1000, 1000));
    }
}
