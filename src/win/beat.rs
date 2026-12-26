//! The beat of the main display. Windows puts the pictures of all displays together in time with that one, also those of a
//! quicker one (measured for the flight of windows), so the Dock and the bars on the others follow it too.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};

/// Tells when the main display starts a new picture. `DwmFlush` follows the quickest display instead: next to one with
/// 165 pictures a second, drawing for one with 144 gets out of step and pictures are lost.
///
/// A thread of its own does the waiting. It has happened that the driver never came back from it, although others that
/// asked anew got their beat: who draws must not be stuck then.
pub struct Beat(RefCell<Waiter>);

struct Waiter {
    ask: Sender<()>,
    beat: Receiver<()>,
    /// How often in a row no beat came, and until when nobody is asked after that.
    lost: u32,
    pause: Option<Instant>,
}

/// Even a display with 24 pictures a second is quicker.
const PATIENCE: Duration = Duration::from_millis(80);

impl Beat {
    /// For the displays as they are now: it has to be made anew when they change.
    pub fn new() -> Beat {
        Beat::from(|| {
            let output = main_output();
            move || match &output {
                Some(o) => unsafe { o.WaitForVBlank() }.is_ok(),
                None => false,
            }
        })
    }

    /// `make` runs on the thread that waits and gives what to wait with; that tells whether it could.
    fn from<W: FnMut() -> bool>(make: impl FnOnce() -> W + Send + 'static) -> Beat {
        Beat(RefCell::new(Waiter::new(make)))
    }

    pub fn wait(&self) {
        let mut w = self.0.borrow_mut();
        if w.wait() {
            return;
        }
        let lost = w.lost;
        // The thread that hangs is left to itself. After the first time another one is asked at once.
        *w = Beat::new().0.into_inner();
        w.lost = lost;
        w.pause = (lost > 1).then(|| Instant::now() + Duration::from_secs(1 << lost.min(6)));
    }
}

impl Waiter {
    fn new<W: FnMut() -> bool>(make: impl FnOnce() -> W + Send + 'static) -> Waiter {
        let (ask, asked) = channel();
        let (tell, beat) = channel();
        std::thread::spawn(move || {
            let mut wait = make();
            while asked.recv().is_ok() {
                if !wait() {
                    let _ = unsafe { DwmFlush() };
                }
                if tell.send(()).is_err() {
                    return;
                }
            }
        });
        Waiter { ask, beat, lost: 0, pause: None }
    }

    /// `false` when there was no beat for far too long.
    fn wait(&mut self) -> bool {
        if self.pause.is_some_and(|p| Instant::now() < p) {
            std::thread::sleep(Duration::from_millis(6));
            return true;
        }
        self.pause = None;
        if self.ask.send(()).is_ok() && self.beat.recv_timeout(PATIENCE).is_ok() {
            self.lost = 0;
            return true;
        }
        self.lost += 1;
        false
    }
}

pub fn main_output() -> Option<IDXGIOutput> {
    output_of(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }.0 as isize)
}

/// What the graphics card calls a display.
pub fn output_of(display: isize) -> Option<IDXGIOutput> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapters = (0..).map_while(|i| factory.EnumAdapters1(i).ok());
        let mut outputs = adapters.flat_map(|a| (0..).map_while(move |i| a.EnumOutputs(i).ok()));
        outputs.find(|o| o.GetDesc().is_ok_and(|d| d.Monitor.0 as isize == display))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_waits_for_long() {
        // Also without any display, as on a build server.
        let beat = Beat::new();
        let t = std::time::Instant::now();
        (0..10).for_each(|_| beat.wait());
        assert!(t.elapsed().as_secs_f32() < 2.0, "{:?}", t.elapsed());
    }

    #[test]
    fn a_driver_that_never_answers_stops_nobody() {
        let beat = Beat::from(|| || {
            std::thread::sleep(Duration::from_secs(3600));
            true
        });
        let t = Instant::now();
        beat.wait();
        assert!(t.elapsed() < Duration::from_millis(400), "{:?}", t.elapsed());
        // The next one is asked and answers.
        let t = Instant::now();
        (0..5).for_each(|_| beat.wait());
        assert!(t.elapsed() < Duration::from_secs(1) && beat.0.borrow().lost == 0, "{:?}", t.elapsed());
    }
}
