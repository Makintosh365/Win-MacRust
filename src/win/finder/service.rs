//! The interactive user's Finder. No desktop settings, guard, Dock or elevated process.
//! The notification area and explicit command line switches control its lifetime.

mod startup;
mod win_e;

use std::cell::Cell;
use std::sync::mpsc::channel;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::{Desk, Line, config, instead};
use crate::ui::t;
use crate::win::{shell, startup_error};

const SERVICE: PCWSTR = w!("OrchardFinderService");
const DESKTOP: PCWSTR = w!("OrchardDesktopFinder");
const SETUP: PCWSTR = w!("Local\\Orchard Finder Startup");
const ONLY: PCWSTR = w!("Local\\Orchard Finder Service");
const OPEN: u32 = WM_APP + 71;
const ICON: u32 = WM_APP + 72;
const RETRY: usize = 1;

fn find(class: PCWSTR) -> Option<HWND> {
    unsafe { FindWindowW(class, PCWSTR::null()) }.ok()
}

pub(super) fn running() -> bool {
    find(SERVICE).is_some()
}
pub(super) fn desktop_running() -> bool {
    find(DESKTOP).is_some()
}

fn send(class: PCWSTR, message: u32) -> bool {
    find(class).is_some_and(|h| unsafe { PostMessageW(Some(h), message, WPARAM(0), LPARAM(0)) }.is_ok())
}

pub(super) fn open_if_running() -> bool {
    send(SERVICE, OPEN)
}

pub(crate) fn command(mode: &str) -> Result<(), String> {
    // Concurrent manual and automatic starts see a fully initialized service, or get the next turn.
    let setup = shell::Turn::acquire(SETUP, 5000)
        .ok_or_else(|| t("Не удалось завершить предыдущий запуск Finder.", "The previous Finder startup has not finished.").to_owned())?;
    if matches!(mode, "--finder-stop" | "--finder-disable") {
        if mode == "--finder-disable" {
            startup::set(false)?;
        }
        if running() && (!send(SERVICE, WM_CLOSE) || shell::Turn::acquire(ONLY, 3000).is_none()) && running() {
            return Err(t("Не удалось остановить фоновый Finder.", "Could not stop Finder in the background.").into());
        }
        return Ok(());
    }

    let enable = mode == "--finder-enable";
    if running() {
        if enable {
            startup::set(true)?;
        }
        return Ok(());
    }
    let Some(only) = shell::Turn::acquire(ONLY, 1000) else {
        return Err(t(
            "Не удалось запустить фоновый Finder. Повторите запуск.",
            "Could not start Finder in the background. Please try again.",
        )
        .into());
    };

    let (ask, asked) = channel();
    let thread = unsafe {
        let _ = OleInitialize(None);
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    let line = Line { ask, thread };
    let control = Control::start(only, line.clone())?;
    if enable {
        startup::set(true)?;
    }
    drop(setup);
    let pen = config::Pen::new();
    let mut desk = Desk::new(Default::default());
    desk.writer = pen.finder();
    desk.run_with(&asked, false, Some(control));
    // Keep an independent sender until all windows close, even after the watcher has stopped.
    drop(line);
    Ok(())
}

#[derive(Default, Clone, Copy)]
pub(super) struct Request {
    pub computer: bool,
    pub stop: bool,
    menu: bool,
    shell: bool,
}

thread_local! {
    static ASK: Cell<Request> = const { Cell::new(Request { computer: false, stop: false, menu: false, shell: false }) };
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
}

/// Defer every operation that can block or enter another message loop until after DispatchMessage.
unsafe extern "system" fn proc(h: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut request = ASK.get();
    match message {
        OPEN => request.computer = true,
        WM_HOTKEY if wp.0 == win_e::ID as usize => request.computer = true,
        ICON => match lp.0 as u32 & 0xffff {
            WM_LBUTTONUP | NIN_SELECT | 0x401 => request.computer = true, // NIN_KEYSELECT
            WM_CONTEXTMENU | WM_RBUTTONUP => request.menu = true,
            _ => {}
        },
        WM_CLOSE => request.stop = true,
        WM_TIMER if wp.0 == RETRY => request.shell = true,
        m if m != 0 && m == TASKBAR.get() => request.shell = true,
        _ => return unsafe { DefWindowProcW(h, message, wp, lp) },
    }
    ASK.set(request);
    LRESULT(0)
}

struct Window(HWND);

impl Window {
    fn new(class: PCWSTR) -> windows::core::Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let info = WNDCLASSW { hInstance: instance.into(), lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() };
            if RegisterClassW(&info) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(windows::core::Error::from_thread());
            }
            // A top-level tool window can receive TaskbarCreated after Explorer restarts.
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!("Orchard Finder"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            Ok(Self(h))
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Resident {
    _shortcut: Option<win_e::Shortcut>,
    _watch: instead::Watch,
    _only: shell::Turn,
}

/// The full desktop also has a receiver. If both run, its Finder owns new windows and their menus.
pub(super) struct Control {
    window: Window,
    resident: Option<Resident>,
}

impl Control {
    pub fn desktop() -> Option<Self> {
        Some(Self { window: Window::new(DESKTOP).ok()?, resident: None })
    }

    fn start(only: shell::Turn, line: Line) -> Result<Self, String> {
        let window = Window::new(SERVICE).map_err(|e| e.to_string())?;
        let watch = instead::Watch::begin(line, true).ok_or_else(|| {
            t("Windows не удалось подключить Finder к открытию папок.", "Could not connect Finder to folder opening.").to_owned()
        })?;
        // If a shortcut is unavailable, the normal Explorer window will still reach the watcher.
        let shortcut = win_e::Shortcut::new(window.0);
        TASKBAR.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        icon(window.0, true);
        let resident = Resident { _shortcut: shortcut, _watch: watch, _only: only };
        Ok(Self { window, resident: Some(resident) })
    }

    pub fn take(&mut self) -> Request {
        let mut req = ASK.take();
        if self.resident.is_none() {
            return Request { computer: req.computer, ..Default::default() };
        }
        if req.shell {
            icon(self.window.0, true);
        }
        if req.menu {
            match menu(self.window.0) {
                COMPUTER => req.computer = true,
                STOP => req.stop = true,
                DISABLE => match startup::set(false) {
                    Ok(()) => req.stop = true,
                    Err(message) => startup_error(&message),
                },
                _ => {}
            }
        }
        if req.computer && send(DESKTOP, OPEN) {
            req.computer = false;
        }
        req
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        if self.resident.is_some() {
            icon(self.window.0, false);
        }
    }
}

fn icon(window: HWND, show: bool) {
    unsafe {
        let _ = KillTimer(Some(window), RETRY);
        let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() };
        if !show {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            return;
        }
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = ICON;
        let instance = GetModuleHandleW(None).ok().map(Into::into);
        data.hIcon = LoadIconW(instance, PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default();
        let tip = t("Orchard Finder — Мой компьютер (Win+E)", "Orchard Finder — This PC (Win+E)");
        for (c, x) in data.szTip.iter_mut().zip(tip.encode_utf16()) {
            *c = x;
        }
        if Shell_NotifyIconW(NIM_ADD, &data).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        } else {
            // At login the notification area may not exist yet. No idle polling once the icon is present.
            SetTimer(Some(window), RETRY, 3000, None);
        }
    }
}

const COMPUTER: i32 = 1;
const STOP: i32 = 2;
const DISABLE: i32 = 3;

fn menu(owner: HWND) -> i32 {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return 0 };
        let add = |id: i32, title: &str| {
            let _ = AppendMenuW(m, MF_STRING, id as usize, &HSTRING::from(title));
        };
        add(COMPUTER, t("Мой компьютер\tWin+E", "This PC\tWin+E"));
        let _ = SetMenuDefaultItem(m, COMPUTER as u32, 0);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        add(STOP, t("Остановить до следующего входа", "Stop until next sign-in"));
        add(DISABLE, t("Отключить автозапуск и остановить", "Disable startup and stop"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(owner);
        let choice = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, owner, None).0;
        let _ = DestroyMenu(m);
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        choice
    }
}
