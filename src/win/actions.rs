//! What a click does.

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::ui::t;

const CTRL: u16 = VK_CONTROL.0;
const SHIFT: u16 = VK_SHIFT.0;
const ALT: u16 = VK_MENU.0;
const WIN: u16 = VK_LWIN.0;

/// Keys that are pressed together. The app in front receives them: Orchard's windows never take the focus.
pub type Keys = &'static [u16];

pub const START: Keys = &[WIN];
pub const CONTROLS: Keys = &[WIN, b'A' as u16];
/// A picture of a part of the screen, and the list of screens nearby that can show this one.
pub const SHOT: Keys = &[WIN, SHIFT, b'S' as u16];
pub const CAST: Keys = &[WIN, b'K' as u16];
/// A film of a part of the screen, and the desktop without its windows.
pub const RECORD: Keys = &[WIN, SHIFT, b'R' as u16];
pub const DESKTOP: Keys = &[WIN, b'D' as u16];
pub const CALENDAR: Keys = &[WIN, b'N' as u16];
pub const TASK_VIEW: Keys = &[WIN, VK_TAB.0];
pub const NEW_DESKTOP: Keys = &[WIN, CTRL, b'D' as u16];
const LEFT_DESKTOP: Keys = &[WIN, CTRL, VK_LEFT.0];
const RIGHT_DESKTOP: Keys = &[WIN, CTRL, VK_RIGHT.0];
pub const NEW: Keys = &[CTRL, b'N' as u16];
pub const OPEN: Keys = &[CTRL, b'O' as u16];
pub const SAVE: Keys = &[CTRL, b'S' as u16];
pub const SAVE_AS: Keys = &[CTRL, SHIFT, b'S' as u16];
pub const PRINT: Keys = &[CTRL, b'P' as u16];
pub const UNDO: Keys = &[CTRL, b'Z' as u16];
pub const REDO: Keys = &[CTRL, b'Y' as u16];
pub const CUT: Keys = &[CTRL, b'X' as u16];
pub const COPY: Keys = &[CTRL, b'C' as u16];
pub const PASTE: Keys = &[CTRL, b'V' as u16];
pub const ALL: Keys = &[CTRL, b'A' as u16];
pub const FIND: Keys = &[CTRL, b'F' as u16];
pub const LARGER: Keys = &[CTRL, VK_OEM_PLUS.0];
pub const SMALLER: Keys = &[CTRL, VK_OEM_MINUS.0];
pub const ACTUAL: Keys = &[CTRL, b'0' as u16];
pub const FULL: Keys = &[VK_F11.0];
pub const HELP: Keys = &[VK_F1.0];
pub const CLOSE_WINDOW: Keys = &[ALT, VK_F4.0];

pub fn press(keys: Keys) {
    let key = |k: &u16, up: bool| {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if [WIN, VK_LEFT.0, VK_RIGHT.0].contains(k) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(*k), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
    };
    let all: Vec<INPUT> = keys.iter().map(|k| key(k, false)).chain(keys.iter().rev().map(|k| key(k, true))).collect();
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

/// Presses keys once what is closing now is gone from the screen.
pub fn press_later(keys: Keys) {
    aside(move || {
        std::thread::sleep(std::time::Duration::from_millis(320));
        press(keys);
    });
}

/// Goes to another desktop, so many to the right. Windows has only the way from one to the next.
pub fn switch_desktop(by: i32) {
    aside(move || {
        for _ in 0..by.unsigned_abs() {
            press(if by < 0 { LEFT_DESKTOP } else { RIGHT_DESKTOP });
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    });
}

/// Runs something that may take a while, or shows a question, away from the animations.
pub fn aside(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        f();
    });
}

fn execute(file: &str, args: &str, show: SHOW_WINDOW_CMD) {
    let (file, args) = (HSTRING::from(file), HSTRING::from(args));
    let a = if args.is_empty() { PCWSTR::null() } else { PCWSTR(args.as_ptr()) };
    unsafe { ShellExecuteW(None, w!("open"), &file, a, PCWSTR::null(), show) };
}

pub fn open(target: impl Into<String>) {
    let target = target.into();
    aside(move || execute(&target, "", SW_SHOWNORMAL));
}

pub fn show_in_folder(file: &str) {
    let args = format!("/select,\"{file}\"");
    aside(move || execute("explorer.exe", &args, SW_SHOWNORMAL));
}

/// Brings windows to the front, the first one on top.
pub fn activate(windows: &[isize]) {
    unsafe {
        for &w in super::stage::pick(windows).iter().rev() {
            let h = HWND(w as *mut _);
            if IsIconic(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
        }
    }
}

pub fn minimize(windows: &[isize]) {
    for &w in windows {
        let _ = unsafe { ShowWindowAsync(HWND(w as *mut _), SW_MINIMIZE) };
    }
}

/// Fills the screen with a window, or gives it its size back.
pub fn zoom(window: isize) {
    let h = HWND(window as *mut _);
    unsafe {
        let big = IsZoomed(h).as_bool();
        let _ = ShowWindowAsync(h, if big { SW_RESTORE } else { SW_MAXIMIZE });
    }
}

/// Asks windows to close, as their own button does: unsaved work is asked about by the program itself.
pub fn close(windows: &[isize]) {
    for &w in windows {
        let _ = unsafe { PostMessageW(Some(HWND(w as *mut _)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) };
    }
}

/// Enter means no: whoever presses it twice for the row in Spotlight must not have ended everything by that.
const QUESTION: MESSAGEBOX_STYLE = MESSAGEBOX_STYLE(MB_YESNO.0 | MB_ICONQUESTION.0 | MB_TOPMOST.0 | MB_SETFOREGROUND.0 | MB_DEFBUTTON2.0);

fn agreed(question: &str) -> bool {
    // The key that has led here would answer at once while it is still down.
    for _ in 0..200 {
        if !super::held(VK_RETURN) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let q = HSTRING::from(question);
    unsafe { MessageBoxW(None, &q, w!("Orchard"), QUESTION) == IDYES }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Sleep,
    Restart,
    ShutDown,
    Lock,
    LogOut,
}

pub fn power(p: Power) {
    aside(move || {
        let end = |args: &str| execute("shutdown.exe", args, SW_HIDE);
        match p {
            Power::Sleep => {
                let _ = unsafe { SetSuspendState(false, false, false) };
            }
            Power::Lock => {
                let _ = unsafe { LockWorkStation() };
            }
            Power::Restart if agreed(t("Перезагрузить компьютер?", "Restart the computer?")) => end("/r /t 0"),
            Power::ShutDown if agreed(t("Выключить компьютер?", "Shut down the computer?")) => end("/s /t 0"),
            Power::LogOut if agreed(t("Завершить сеанс?", "Log out?")) => end("/l"),
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_never_ends_everything() {
        assert!(QUESTION.contains(MB_DEFBUTTON2) && QUESTION.contains(MB_YESNO));
    }
}
