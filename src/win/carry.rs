//! Files that the user takes with the mouse out of a folder that is open over the Dock, into any other window.
//!
//! Windows keeps the thread that carries something busy until it is let go. That must not be the one that draws, so it is
//! a thread of its own, which shares the mouse with the one on whose window the button went down.
//!
//! All that the mouse does goes to that window until the button is let go, wherever the pointer is. If it is destroyed
//! meanwhile, as a sheet that closes behind the pointer is, Windows gives the end of it to whatever lies under the pointer,
//! and the file hangs there for ever (25.12.2026). So such windows wait until the hand is empty.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use windows::Win32::Foundation::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::finder::clip;
use super::held;

/// The pointer has to go this far with the button down, in points, before a click becomes a drag. In a list it is more:
/// there people also slide to another row before they let go.
pub const START: f32 = 4.0;
pub const START_IN_LIST: f32 = 9.0;

thread_local! {
    /// What this thread has given out, and the windows that wait for its end.
    static OUT: RefCell<(Vec<Arc<AtomicBool>>, Vec<isize>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

/// Takes over a window that is about to be destroyed while something is carried. Returns whether it does.
pub fn keeps(window: HWND) -> bool {
    OUT.with_borrow_mut(|(out, waiting)| {
        let busy = out.iter().any(|o| !o.load(SeqCst));
        if busy {
            waiting.push(window.0 as isize);
            // Out of sight. Hidden it might lose the mouse as well.
            let _ = unsafe { SetWindowPos(window, None, -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING) };
        }
        busy
    })
}

/// Lets go of the windows that nobody needs any more.
pub fn sweep() {
    let gone = OUT.with_borrow_mut(|(out, waiting)| {
        out.retain(|o| !o.load(SeqCst));
        if out.is_empty() { std::mem::take(waiting) } else { Vec::new() }
    });
    // Not while the list is borrowed: a window that goes may take another one along.
    gone.into_iter().for_each(|w| drop(unsafe { DestroyWindow(HWND(w as *mut _)) }));
}

/// What is on its way. It goes on by itself, whether anybody still has this or not.
pub struct Carry(Arc<AtomicBool>);

impl Carry {
    /// Takes files while the button is held. `tell` is the window that wakes up once they are let go.
    pub fn start(files: Vec<PathBuf>, tell: isize) -> Carry {
        let done = Arc::new(AtomicBool::new(false));
        OUT.with_borrow_mut(|(out, _)| out.push(done.clone()));
        let (over, desk) = (done.clone(), unsafe { GetCurrentThreadId() });
        let work = move || unsafe {
            if OleInitialize(None).is_ok() {
                // Never shown; Windows wants something that the files come from.
                let own = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!("Orchard"), WS_POPUP, 0, 0, 0, 0, None, None, None, None);
                if let Ok(own) = own {
                    let me = GetCurrentThreadId();
                    let shared = AttachThreadInput(me, desk, true).as_bool();
                    // Without the button Windows would let go at once, onto whatever is there.
                    if shared && held(VK_LBUTTON) {
                        clip::carry_out(own, &files);
                    }
                    if shared {
                        let _ = AttachThreadInput(me, desk, false);
                    }
                    let _ = DestroyWindow(own);
                }
                OleUninitialize();
            }
            over.store(true, SeqCst);
            let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_NULL, WPARAM(0), LPARAM(0));
        };
        if std::thread::Builder::new().name("carry".into()).spawn(work).is_err() {
            done.store(true, SeqCst);
        }
        Carry(done)
    }

    pub fn is_over(&self) -> bool {
        self.0.load(SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::window::{self, Layer};

    #[test]
    fn a_sheet_that_closes_waits_for_the_hand() {
        window::register();
        let there = |l: isize| unsafe { IsWindow(Some(HWND(l as *mut _))) }.as_bool();
        let done = Arc::new(AtomicBool::new(false));
        let layer = || Layer::new(w!("Orchard Test")).unwrap();
        let (before, sheet) = (layer(), layer());
        let (first, second) = (before.id(), sheet.id());
        drop(before);
        assert!(!there(first), "nothing is carried yet");
        OUT.with_borrow_mut(|(out, _)| out.push(done.clone()));
        drop(sheet);
        sweep();
        assert!(there(second), "the end of the drag would go to somebody else");
        done.store(true, SeqCst);
        sweep();
        assert!(!there(second));
    }
}
