//! Windows normally reserves Win+E. Try RegisterHotKey first. If Explorer has already
//! taken the combination, listen only for E on a dedicated message thread. No disk,
//! COM or rendering work and no waits on the input path.

use std::cell::Cell;
use std::sync::mpsc::channel;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::OPEN;
use crate::win::{
    held,
    keys::{Combo, HotKey},
    switcher,
};

pub(super) const ID: i32 = 0x46;
thread_local! {
    static TO: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static OURS: Cell<bool> = const { Cell::new(false) };
}

/// Only plain Win+E, once per press. Always pair a consumed down with its own up,
/// even if the user lets go of Win first. A failed post lets Explorer take over.
fn take(ours: &mut bool, up: bool, plain: bool, open: impl FnOnce() -> bool) -> bool {
    if up {
        return std::mem::take(ours);
    }
    if !*ours && plain {
        *ours = open();
    }
    *ours
}

fn combination(win: bool, ctrl: bool, alt: bool, shift: bool) -> bool {
    win && !ctrl && !alt && !shift
}

unsafe extern "system" fn key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // Windows keeps this alive for the duration of this call only.
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if k.vkCode == VK_E.0 as u32 {
            let up = k.flags.contains(LLKHF_UP);
            let mut ours = OURS.get();
            let plain = !up && !ours && combination(held(VK_LWIN) || held(VK_RWIN), held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT));
            let consumed = take(&mut ours, up, plain, || {
                if unsafe { PostMessageW(Some(TO.get()), OPEN, WPARAM(0), LPARAM(0)) }.is_err() {
                    return false;
                }
                // Otherwise Windows might also treat releasing Win as a request for the Start menu.
                switcher::press_nobody();
                true
            });
            OURS.set(ours);
            if consumed {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

pub(super) struct Shortcut {
    _hotkey: Option<HotKey>,
    thread: Option<u32>,
}

impl Shortcut {
    pub fn new(window: HWND) -> Option<Self> {
        if let Some(hotkey) = HotKey::new(window, ID, Combo::parse("win+e")?) {
            return Some(Self { _hotkey: Some(hotkey), thread: None });
        }
        let (ready, started) = channel();
        let receiver = window.0 as isize;
        std::thread::Builder::new()
            .name("Win+E".into())
            .spawn(move || unsafe {
                TO.set(HWND(receiver as *mut _));
                let mut m = MSG::default();
                let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
                let Ok(module) = GetModuleHandleW(None) else { return };
                let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), Some(module.into()), 0) else { return };
                if ready.send(GetCurrentThreadId()).is_ok() {
                    while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
                }
                let _ = UnhookWindowsHookEx(hook);
            })
            .ok()?;
        Some(Self { _hotkey: None, thread: Some(started.recv().ok()?) })
    }
}

impl Drop for Shortcut {
    fn drop(&mut self) {
        if let Some(t) = self.thread {
            let _ = unsafe { PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_win_and_e_with_no_other_modifiers() {
        for mask in 0..16 {
            assert_eq!(combination(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0), mask == 1);
        }
    }

    #[test]
    fn no_repeats_and_no_swallowing_letters_or_failed_requests() {
        let mut ours = false;
        assert!(!take(&mut ours, false, false, || unreachable!()));
        assert!(!take(&mut ours, true, true, || unreachable!()));
        assert!(!take(&mut ours, false, true, || false));
        assert!(!take(&mut ours, true, false, || unreachable!()));
        assert!(take(&mut ours, false, true, || true));
        assert!(take(&mut ours, false, true, || unreachable!()));
        assert!(take(&mut ours, true, false, || unreachable!()));
        assert!(!take(&mut ours, false, false, || unreachable!()));
    }
}
