//! Emptying the bin: the question before it, and the work itself, which nothing else begins.

use std::sync::Arc;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LBUTTON, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow, WindowFromPoint};
use windows::core::w;

use super::window::{self, Input, Layer};
use super::worker::{Ask, TRASH};
use super::{Desk, actions, cursor, drag, held};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::Backdrop;
use crate::ui::alert::Alert;
use crate::ui::{bar, t};

pub struct Host {
    open: Option<Open>,
    /// What really empties it. Tests have something else here.
    work: Arc<dyn Fn() + Send + Sync>,
}

struct Open {
    alert: Alert,
    /// The display it is on.
    at: usize,
    layer: Layer,
    canvas: Canvas,
    /// Who had the keyboard before.
    before: isize,
    /// How often it may still ask for the keyboard.
    asks: u8,
}

impl Host {
    pub fn new() -> Host {
        Host { open: None, work: Arc::new(empty) }
    }

    /// With something else in the place of the real work.
    #[cfg(test)]
    pub fn pretend(work: impl Fn() + Send + Sync + 'static) -> Host {
        Host { open: None, work: Arc::new(work) }
    }

    pub fn owns(&self, window: isize) -> bool {
        self.open.as_ref().is_some_and(|o| o.layer.id() == window)
    }

    #[cfg(test)]
    pub fn window(&self) -> Option<isize> {
        self.open.as_ref().map(|o| o.layer.id())
    }

    pub fn display(&self) -> Option<usize> {
        self.open.as_ref().map(|o| o.at)
    }

    pub fn has_keys(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.alert.is_open() && unsafe { GetForegroundWindow() } == o.layer.hwnd)
    }

    pub fn drop_now(&mut self) {
        self.open = None;
    }

    /// The bin looks empty from now on, and is emptied on a thread of its own.
    fn begin(&self, tell: std::sync::mpsc::Sender<Ask>) {
        let work = self.work.clone();
        let _ = tell.send(Ask::Emptying);
        actions::aside(move || {
            work();
            // Now it is looked at: something may have stayed.
            let _ = tell.send(Ask::Bin);
        });
    }
}

/// Empties the bins of all disks. The user has been asked already.
#[cfg(not(test))]
fn empty() {
    use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHEmptyRecycleBinW};
    let _ = unsafe { SHEmptyRecycleBinW(None, windows::core::PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI) };
}

/// No test ever comes near the bin of whoever runs it.
#[cfg(test)]
fn empty() {
    panic!("a test tried to empty the bin");
}

impl Desk {
    /// Asks whether the bin is to be emptied.
    pub(super) fn ask_about_bin(&mut self) {
        if let Some(o) = self.bin.open.as_ref().filter(|o| o.alert.is_open()) {
            return o.layer.take_keyboard();
        }
        self.clear_the_screen();
        let k = self.k;
        let points = self.points();
        let title = t("Вы действительно хотите навсегда удалить объекты из Корзины?", "Are you sure you want to permanently erase the items in the Trash?");
        let words = t("Это действие нельзя отменить.", "You can’t undo this action.");
        let buttons = [t("Отменить", "Cancel"), t("Очистить Корзину", "Empty Trash")];
        let picture = self.snapshot.looks.get(TRASH).and_then(|l| l.icon.clone());
        let mut alert = Alert::new(title, words, buttons, picture, points, bar::HEIGHT, self.snapshot.dark, &mut self.text);
        let win = alert.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let (x, y) = self.corner(win);
        let shot = window::capture(x, y, w, h);
        alert.dress(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k), k);
        let before = unsafe { GetForegroundWindow() }.0 as isize;
        let Ok(layer) = Layer::with_keyboard(w!("Orchard Question")) else { return };
        self.bin.open = Some(Open { alert, at: self.displays.here(), layer, canvas: Canvas::new(w, h), before, asks: 30 });
    }

    /// Moves the question on. Returns whether another frame is needed.
    pub(super) fn run_bin(&mut self, at: (f32, f32), dt: f32) -> bool {
        let Some(win) = self.bin.open.as_ref().map(|o| o.alert.window()) else { return false };
        let (k, (x, y)) = (self.k, self.corner(win));
        let Some(o) = &mut self.bin.open else { return false };
        o.alert.point(at);
        let moved = o.alert.step(dt);
        if moved {
            o.alert.paint(&mut o.canvas, &mut self.text, k);
            o.layer.show(&o.canvas, x, y);
        }
        if o.alert.gone() {
            let (own, before) = (o.layer.hwnd, HWND(o.before as *mut _));
            unsafe {
                if GetForegroundWindow() == own {
                    let _ = SetForegroundWindow(before);
                }
            }
            self.bin.open = None;
            return true;
        }
        // Windows can need a moment before it hands the keyboard over.
        let mine = unsafe { GetForegroundWindow() } == o.layer.hwnd;
        if mine || !o.alert.is_open() {
            o.asks = 0;
        } else if o.asks > 0 {
            o.asks -= 1;
            o.layer.take_keyboard();
        }
        // Until Enter counts nobody else may wake us.
        let (x, y) = cursor();
        let over = unsafe { WindowFromPoint(POINT { x, y }) } == o.layer.hwnd;
        moved || o.asks > 0 || o.alert.is_new() || over && held(VK_LBUTTON)
    }

    pub(super) fn on_bin(&mut self, input: Input, at: (f32, f32)) {
        let Some(o) = &mut self.bin.open else { return };
        match input {
            Input::LeftDown => o.alert.press(at),
            Input::LeftUp => {
                drag::release();
                let answer = o.alert.release(at);
                self.answer_bin(answer);
            }
            _ => {}
        }
    }

    pub(super) fn bin_key(&mut self, vk: u16) {
        let key = [(VK_RETURN.0, true), (VK_ESCAPE.0, false)].into_iter().find(|k| k.0 == vk).map(|k| k.1);
        if let (Some(enter), Some(o)) = (key, &mut self.bin.open) {
            let answer = o.alert.key(enter);
            self.answer_bin(answer);
        }
    }

    fn answer_bin(&mut self, answer: Option<bool>) {
        if let Some(o) = self.bin.open.as_ref().filter(|_| answer.is_some()) {
            o.layer.let_clicks_through();
        }
        if answer == Some(true) {
            self.bin.begin(self.ask.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn the_bin_looks_empty_before_the_work_is_done() {
        // Nothing is emptied: something else stands in for it.
        let done = Arc::new(AtomicU32::new(0));
        let (count, (go, wait)) = (done.clone(), channel::<()>());
        let wait = std::sync::Mutex::new(wait);
        let host = Host::pretend(move || {
            wait.lock().unwrap().recv().unwrap();
            count.fetch_add(1, SeqCst);
        });
        let (tell, told) = channel();
        host.begin(tell);
        assert!(matches!(told.recv_timeout(Duration::from_secs(5)), Ok(Ask::Emptying)));
        assert!(told.recv_timeout(Duration::from_millis(50)).is_err() && done.load(SeqCst) == 0, "it is still at work");
        go.send(()).unwrap();
        assert!(matches!(told.recv_timeout(Duration::from_secs(5)), Ok(Ask::Bin)));
        assert_eq!(done.load(SeqCst), 1);
    }
}
