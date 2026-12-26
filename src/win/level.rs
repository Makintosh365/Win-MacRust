//! The sign for the volume and the brightness when their keys are pressed.
//!
//! Windows shows its own sign when *it* handles a key for the volume, and nothing else shows it: a program that changes
//! the volume does not. So Orchard takes those keys, as any program may (`RegisterHotKey`), and turns the volume itself.
//! Nothing of Windows is hidden or changed, and the keys are given back as soon as Orchard is gone, however it ends. If
//! another program has the keys already, Windows or that one goes on as before.
//!
//! The keys for the brightness of a laptop never reach a program: the firmware has done everything before, and Windows
//! shows its sign for that. Those are left alone. For displays on a cable there are no such keys at all, and the user can
//! choose some.

use windows::Win32::Foundation::HWND;
use windows::core::w;

use super::config::Settings;
use super::keys::{HotKey, LOUDER, MUTE, QUIETER};
use super::window::{self, Layer};
use super::{Desk, controls, worker};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::Backdrop;
use crate::ui::control::level::Level;
use crate::ui::control::{Kind, Panes, State};

/// The numbers of the keys.
const UP: i32 = 40;
const DOWN: i32 = 41;
const SILENT: i32 = 42;
const BRIGHTER: i32 = 43;
const DARKER: i32 = 44;

pub struct Host {
    keys: Vec<HotKey>,
    /// How far one key goes.
    step: f32,
    /// A key was pressed, and the answer has not come yet.
    waits: Option<Kind>,
    open: Option<Open>,
}

struct Open {
    ui: Level,
    /// Where its display begins, and the pixels to a point there: another one may be in use before it goes.
    origin: (i32, i32),
    k: f32,
    layer: Layer,
    panes: Panes,
    canvas: Canvas,
}

impl Host {
    /// `window` is told about the keys.
    pub fn new(window: HWND, s: &Settings) -> Host {
        let mut keys: Vec<HotKey> = Vec::new();
        // The tests of the whole desk leave the keyboard alone.
        if s.level_sign && !cfg!(test) {
            keys.extend([(UP, LOUDER), (DOWN, QUIETER), (SILENT, MUTE)].into_iter().filter_map(|(id, k)| HotKey::repeating(window, id, k)));
            // Only all three together: else a part of the keys would have one sign and the rest the other.
            if keys.len() < 3 {
                keys.clear();
            }
        }
        keys.extend([(BRIGHTER, s.brighter_key), (DARKER, s.darker_key)].into_iter().filter_map(|(id, k)| HotKey::repeating(window, id, k?)));
        Host { keys, step: 1.0 / s.volume_steps, waits: None, open: None }
    }

    pub fn owns(&self, key: i32) -> bool {
        self.keys.iter().any(|k| k.id() == key)
    }

    pub fn drop_now(&mut self) {
        self.open = None;
    }
}

/// What the sign says for a level: the name of what plays, or that it is the display.
fn words(kind: Kind, s: &State) -> Option<(String, f32)> {
    match kind {
        Kind::Sound => {
            let name = s.outputs.iter().find(|o| o.current).map(|o| o.name.clone());
            Some((name.unwrap_or_else(|| Kind::Sound.name().into()), s.sound?))
        }
        _ => Some((Kind::Display.name().into(), s.display?)),
    }
}

impl Desk {
    pub(super) fn level_key(&mut self, key: i32) {
        let (step, bright) = (self.level.step, 1.0 / 16.0);
        let (kind, ask) = match key {
            UP => (Kind::Sound, controls::Ask::Louder(step)),
            DOWN => (Kind::Sound, controls::Ask::Louder(-step)),
            SILENT => (Kind::Sound, controls::Ask::Mute),
            BRIGHTER => (Kind::Display, controls::Ask::Brighter(bright)),
            _ => (Kind::Display, controls::Ask::Brighter(-bright)),
        };
        self.level.waits = Some(kind);
        self.ask_control(ask);
    }

    /// There is news about the levels. Only a key brings the sign, not a slider or another program.
    pub(super) fn level_news(&mut self) {
        let Some(kind) = self.level.waits.take() else { return };
        // The sign in the menu bar follows at once and not with the next turn.
        let _ = self.ask.send(worker::Ask::Volume(0));
        // With Control Center open the slider there has moved already.
        if let Some((title, level)) = words(kind, &self.controls).filter(|_| self.center.is_none()) {
            self.show_level(kind, title, level);
        }
    }

    /// Shows the sign on the display in use.
    fn show_level(&mut self, kind: Kind, title: String, level: f32) {
        let (k, origin) = (self.k, self.origin);
        if let Some(o) = self.level.open.as_mut().filter(|o| o.origin == origin) {
            return o.ui.set(kind, title, level);
        }
        let ui = Level::new(kind, title, level, self.free().2);
        let win = ui.window();
        let (x, y) = self.corner(win);
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let shot = window::capture(x, y, w, h);
        let panes = Panes::new(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k), (win.x * k, win.y * k));
        let Ok(layer) = Layer::new(w!("Orchard Level")) else { return };
        layer.let_clicks_through();
        self.level.open = Some(Open { ui, origin, k, layer, panes, canvas: Canvas::new(w, h) });
    }

    /// Moves the sign on. Returns whether there is one.
    pub(super) fn run_level(&mut self, dt: f32) -> bool {
        let Some(o) = &mut self.level.open else { return false };
        if o.ui.step(dt) {
            let (win, k) = (o.ui.window(), o.k);
            o.ui.paint(&mut o.canvas, &mut self.text, &o.panes, k);
            o.layer.show(&o.canvas, (win.x * k).round() as i32 + o.origin.0, (win.y * k).round() as i32 + o.origin.1);
        }
        if o.ui.gone() {
            self.level.open = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::control::Output;

    #[test]
    fn the_sign_names_what_plays() {
        let s = State { sound: Some(0.25), outputs: vec![Output { name: "Наушники".into(), current: true, ..Output::default() }], ..State::default() };
        assert_eq!(words(Kind::Sound, &s), Some(("Наушники".into(), 0.25)));
        assert_eq!(words(Kind::Display, &s), None, "nothing to turn");
        assert_eq!(words(Kind::Sound, &State { sound: Some(0.0), ..State::default() }), Some((Kind::Sound.name().into(), 0.0)));
    }

    #[test]
    fn only_a_key_brings_the_sign_and_it_comes_where_the_user_works() {
        use crate::ui::bar::Part;
        use crate::win::displays::tests::{MAIN, NEXT, Stand, turn, window_called, within};
        let _turn = turn();
        let mut s = Stand::new(&[MAIN, NEXT], |_| {});
        assert!(s.desk.level.keys.is_empty(), "a test leaves the keyboard alone");
        s.desk.controls.sound = Some(0.4);
        s.desk.level_news();
        assert!(window_called("Orchard Level").is_none(), "a slider or another program");
        s.desk.level_key(UP);
        s.desk.level_news();
        s.desk.frame((1000, 1000), 0.01);
        assert!(within(window_called("Orchard Level").unwrap(), &MAIN));
        s.settle((1000, 1000));
        assert!(window_called("Orchard Level").is_none());
        // With Control Center open the slider there shows it.
        s.click(1, Part::Controls);
        s.desk.level_key(SILENT);
        s.desk.level_news();
        assert!(s.desk.level.open.is_none());
        s.desk.close_menu();
        s.desk.level_key(DOWN);
        s.desk.level_news();
        s.desk.frame((1000, 1000), 0.01);
        // With such a scale the clear end of its window may be a pixel further.
        let r = window_called("Orchard Level").unwrap();
        assert!(within((r.0, r.1, r.2 - 1, r.3), &NEXT), "{r:?}");
    }

    /// Takes the keys for the volume for a moment and gives them back; nothing is pressed or changed:
    /// `cargo test --profile quick --lib -- --ignored --nocapture whether_the_keys_are_free`
    #[test]
    #[ignore = "depends on the computer"]
    fn whether_the_keys_are_free() {
        window::register();
        let layer = Layer::new(w!("Orchard Test")).unwrap();
        for (name, key) in [("louder", LOUDER), ("quieter", QUIETER), ("mute", MUTE)] {
            println!("{name}: {}", if HotKey::repeating(layer.hwnd, 40, key).is_some() { "free" } else { "taken" });
        }
    }
}
