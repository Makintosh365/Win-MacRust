//! The windows of the finder: one that takes the keyboard like any other program's, and its shadow, which lies under it
//! and lets every click through. Both show exactly what is in their pixels.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::ui::finder::{Key, Mods, Surface};
use crate::ui::full::Tile;
use crate::win::{snap, split};

pub const CLASS: PCWSTR = w!("OrchardFinder");
pub const CLASS_NAME: &str = "OrchardFinder";

/// Something that happened to a window. Points are pixels from its corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Happening {
    Move(i32, i32),
    Down(i32, i32, u8, Mods),
    Up(i32, i32, Mods),
    /// The right button was let go.
    Context(i32, i32, Mods),
    /// The wheel was pressed.
    Middle(i32, i32, Mods),
    /// Notches to the right and downwards.
    Wheel(i32, i32, f32, f32),
    Leave,
    /// One of the buttons at the side of the mouse, `true` for the one that goes forward.
    Side(bool),
    /// The mouse was taken away in the middle of something.
    Lost,
    /// The message pump can already have seen the matching key-up by
    /// the time the desk consumes this queue. Keep the modifiers with the event.
    Key(Key, Mods),
    /// The same one again, because it is still down.
    Held(Key, Mods),
    Letter(char),
    /// The same one again, because the key is still held.
    Again(char),
    Focus(bool),
    Moved,
    /// The colours, the scale or the displays changed.
    Look,
    Drives,
    Clipboard,
    /// It was let go at an edge of the display and is to take this place.
    Place(Tile),
    /// It gets this half of the display in Split View, or goes back from there.
    Seat(Option<RECT>),
    Close,
}

thread_local! {
    static HAPPENED: RefCell<Vec<(isize, Happening)>> = const { RefCell::new(Vec::new()) };
    static POINTER: Cell<HCURSOR> = const { Cell::new(HCURSOR(std::ptr::null_mut())) };
    /// The shadow of a window and how far it reaches beyond it.
    static SHADOWS: RefCell<HashMap<isize, (isize, i32)>> = RefCell::default();
    /// Shadows that stay at a place of their own while their window goes somewhere else.
    static PINS: RefCell<HashMap<isize, (i32, i32)>> = RefCell::default();
    static HALF: Cell<u16> = const { Cell::new(0) };
}

pub fn take() -> Vec<(isize, Happening)> {
    HAPPENED.with_borrow_mut(std::mem::take)
}

fn push(h: HWND, what: Happening) {
    // Entered while events are being taken: then this one is lost, never a crash.
    HAPPENED.with(|v| {
        if let Ok(mut v) = v.try_borrow_mut() {
            // A good mouse reports far more often than anything is drawn: only the last place counts.
            if matches!(what, Happening::Move(..)) {
                v.pop_if(|l| l.0 == h.0 as isize && matches!(l.1, Happening::Move(..)));
            }
            v.push((h.0 as isize, what));
        }
    });
}

fn mods() -> Mods {
    let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    Mods { ctrl: held(VK_CONTROL), shift: held(VK_SHIFT), alt: held(VK_MENU) }
}

/// Mouse messages carry Shift and Ctrl in the low word. Alt comes from
/// the thread's current input message, before any more are dispatched.
fn mouse_mods(wp: WPARAM) -> Mods {
    Mods {
        ctrl: wp.0 & MK_CONTROL.0 as usize != 0,
        shift: wp.0 & MK_SHIFT.0 as usize != 0,
        alt: unsafe { GetKeyState(VK_MENU.0 as i32) < 0 },
    }
}

/// The shape of the pointer over the window from now on.
pub fn set_pointer(shape: PCWSTR) {
    let c = unsafe { LoadCursorW(None, shape) }.unwrap_or_default();
    if POINTER.replace(c) != c {
        unsafe { SetCursor(Some(c)) };
    }
}

fn key_of(vk: u16, ctrl: bool) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_F2 => Key::F2,
        VK_F5 => Key::F5,
        VK_F11 => Key::F11,
        // By the place of the key and not by its letter: with a Russian layout Ctrl and "С" copies as well.
        VK_OEM_4 if ctrl => Key::Char('['),
        VK_OEM_6 if ctrl => Key::Char(']'),
        VK_OEM_PERIOD if ctrl => Key::Char('.'),
        VIRTUAL_KEY(v @ (0x30..=0x39 | 0x41..=0x5a)) if ctrl => Key::Char((v as u8 as char).to_ascii_lowercase()),
        _ => return None,
    })
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            push(h, Happening::Move(x, y));
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let mods = mouse_mods(wp);
            unsafe { SetCapture(h) };
            push(h, Happening::Down(x, y, if msg == WM_LBUTTONDBLCLK { 2 } else { 1 }, mods));
        }
        WM_LBUTTONUP => {
            push(h, Happening::Up(x, y, mouse_mods(wp)));
            let _ = unsafe { ReleaseCapture() };
        }
        WM_CAPTURECHANGED => push(h, Happening::Lost),
        WM_RBUTTONUP => push(h, Happening::Context(x, y, mouse_mods(wp))),
        WM_MBUTTONDOWN => push(h, Happening::Middle(x, y, mouse_mods(wp))),
        // The buttons at the side of many mice, as in the Explorer.
        WM_XBUTTONUP => push(h, Happening::Side((wp.0 >> 16) as u16 == XBUTTON2)),
        WM_MOUSELEAVE => push(h, Happening::Leave),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let mut p = POINT { x, y };
            let _ = unsafe { ScreenToClient(h, &mut p) };
            let notches = (wp.0 >> 16) as i16 as f32 / 120.0;
            let sideways = msg == WM_MOUSEHWHEEL || wp.0 & MK_SHIFT.0 as usize != 0;
            let (dx, dy) = if msg == WM_MOUSEHWHEEL { (notches, 0.0) } else if sideways { (-notches, 0.0) } else { (0.0, -notches) };
            push(h, Happening::Wheel(p.x, p.y, dx, dy));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let m = mods();
            let key = key_of(wp.0 as u16, m.ctrl).filter(|k| msg == WM_KEYDOWN || matches!(k, Key::Left | Key::Right | Key::Up) || m.ctrl);
            match key {
                Some(k) => push(h, if lp.0 & 1 << 30 != 0 { Happening::Held(k, m) } else { Happening::Key(k, m) }),
                // Alt and F4 and the like.
                None => return unsafe { DefWindowProcW(h, msg, wp, lp) },
            }
        }
        WM_CHAR => {
            let unit = wp.0 as u16;
            // Rare letters come in two halves.
            if (0xd800..0xdc00).contains(&unit) {
                HALF.set(unit);
            } else if let Some(Ok(c)) = char::decode_utf16([HALF.take(), unit].into_iter().filter(|u| *u != 0)).next() {
                push(h, if lp.0 & 1 << 30 != 0 { Happening::Again(c) } else { Happening::Letter(c) });
            }
        }
        WM_SYSCHAR => {}
        WM_SETFOCUS => push(h, Happening::Focus(true)),
        WM_KILLFOCUS => push(h, Happening::Focus(false)),
        WM_SETCURSOR if lp.0 as u16 as u32 == HTCLIENT => {
            unsafe { SetCursor(Some(POINTER.get())) };
            return LRESULT(1);
        }
        WM_WINDOWPOSCHANGED => {
            shadow_follows(h);
            push(h, Happening::Moved);
        }
        WM_DEVICECHANGE => {
            push(h, Happening::Drives);
            return unsafe { DefWindowProcW(h, msg, wp, lp) };
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_THEMECHANGED => {
            push(h, Happening::Look);
            return unsafe { DefWindowProcW(h, msg, wp, lp) };
        }
        // The Alt key alone would wait for a menu this window does not have, and swallow the next key.
        WM_SYSCOMMAND if wp.0 & 0xfff0 == SC_KEYMENU as usize && lp.0 == 0 => {}
        WM_CLIPBOARDUPDATE => push(h, Happening::Clipboard),
        snap::WM_PLACE => {
            if let Some(tile) = snap::tile_of(wp.0) {
                push(h, Happening::Place(tile));
            }
        }
        split::WM_SEAT => push(h, Happening::Seat(Some(split::unpack(wp.0, lp.0)))),
        split::WM_UNSEAT => push(h, Happening::Seat(None)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE => push(h, Happening::Close),
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Puts the shadow where the window is now, or where it was pinned, right behind it.
fn shadow_follows(h: HWND) {
    let Some((shadow, margin)) = SHADOWS.with_borrow(|s| s.get(&(h.0 as isize)).copied()) else { return };
    let pin = PINS.with_borrow(|p| p.get(&(h.0 as isize)).copied());
    let mut r = RECT::default();
    unsafe {
        let there = IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && (margin > 0 || pin.is_some());
        let _ = GetWindowRect(h, &mut r);
        let (x, y) = pin.unwrap_or((r.left - margin, r.top - margin));
        let show = if there { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        let _ = SetWindowPos(HWND(shadow as *mut _), Some(h), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | show);
    }
}

pub fn register() {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // The icon of the program, for Alt and Tab.
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        POINTER.set(class.hCursor);
    }
}

/// A window and its pixels.
pub struct Sheet {
    pub hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut [u8; 4],
    /// What is shown, the memory there is for it, and how large the window is at the moment. While its edge is pulled the
    /// window is a little larger than what it shows: Windows takes far longer for a new size than for new pixels.
    size: (i32, i32),
    room: (i32, i32),
    outer: (i32, i32),
    /// The size it was shown with last: with another one all of it has to be given to Windows.
    last: (i32, i32),
}

/// Memory and pulled windows grow in steps of this many pixels.
const STEP: i32 = 256;

fn steps(v: i32) -> i32 {
    (v + STEP - 1) / STEP * STEP
}

impl Sheet {
    fn new(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, title: PCWSTR) -> windows::core::Result<Sheet> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(ex | WS_EX_LAYERED, CLASS, title, style | WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)?;
            Ok(Sheet { hwnd, dc: CreateCompatibleDC(None), bitmap: HBITMAP::default(), bits: std::ptr::null_mut(), size: (0, 0), room: (0, 0), outer: (0, 0), last: (0, 0) })
        }
    }

    /// The window itself.
    pub fn window() -> windows::core::Result<Sheet> {
        let s = Sheet::new(WS_EX_APPWINDOW, WS_SYSMENU | WS_MINIMIZEBOX, w!("Finder"))?;
        let _ = unsafe { AddClipboardFormatListener(s.hwnd) };
        Ok(s)
    }

    /// Its shadow, which nobody can click on.
    pub fn shadow(of: &Sheet) -> windows::core::Result<Sheet> {
        let s = Sheet::new(WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WINDOW_STYLE(0), PCWSTR::null())?;
        SHADOWS.with_borrow_mut(|all| all.insert(of.id(), (s.id(), 0)));
        Ok(s)
    }

    pub fn id(&self) -> isize {
        self.hwnd.0 as isize
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// How far the shadow reaches; 0 for none.
    pub fn set_margin(&self, margin: i32) {
        SHADOWS.with_borrow_mut(|all| {
            if let Some(s) = all.get_mut(&self.id()) {
                s.1 = margin;
            }
        });
        shadow_follows(self.hwnd);
    }

    /// Keeps the shadow at a place of the desktop, or lets it follow the window again.
    pub fn pin_shadow(&self, at: Option<(i32, i32)>) {
        PINS.with_borrow_mut(|p| match at {
            Some(at) => p.insert(self.id(), at),
            None => p.remove(&self.id()),
        });
        shadow_follows(self.hwnd);
    }

    /// Whether a resize keeps the existing bitmap and its pixels.
    pub fn fits(&self, w: i32, h: i32) -> bool {
        w <= self.room.0 && h <= self.room.1
    }

    /// Makes room for that many pixels. With `loose` the size is about to change again soon.
    pub fn resize(&mut self, w: i32, h: i32, loose: bool) -> bool {
        if !self.fits(w, h) {
            let (rw, rh) = (steps(w).max(self.room.0), steps(h).max(self.room.1));
            unsafe {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: rw, biHeight: -rh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let Ok(new) = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return false };
                SelectObject(self.dc, new.into());
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(self.bitmap.into());
                }
                (self.bitmap, self.bits, self.room) = (new, bits.cast(), (rw, rh));
            }
        }
        let outer = if loose { (steps(w), steps(h)) } else { (w, h) };
        if (self.size, self.outer) != ((w, h), outer) {
            // The rows beyond the old window are already clear inside the same allocation.
            // If the visible buffer changes, clear all its padding, including newly visible strips.
            let (right, bottom) = if self.outer == outer { self.size } else { outer };
            (self.size, self.outer) = ((w, h), outer);
            let (stride, all) = (self.room.0 as usize, self.all());
            if w < right {
                for row in all.chunks_mut(stride).take(h.min(bottom) as usize) {
                    row[w as usize..right as usize].fill([0; 4]);
                }
            }
            if h < bottom {
                for row in all.chunks_mut(stride).take(bottom as usize).skip(h as usize) {
                    row[..right as usize].fill([0; 4]);
                }
            }
        }
        true
    }

    fn all(&mut self) -> &mut [[u8; 4]] {
        if self.bits.is_null() {
            return &mut [];
        }
        // The bitmap has exactly this many pixels of four bytes and belongs to this window alone. GDI is done with them
        // once `show` has returned.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.room.0 * self.room.1) as usize) }
    }

    /// What is shown, to be drawn into.
    pub fn pixels(&mut self) -> Surface<'_> {
        let ((w, h), stride) = (self.size, self.room.0);
        Surface { px: self.all(), w, h, stride }
    }

    /// Whether the window is larger than it looks.
    pub fn is_loose(&self) -> bool {
        self.size != self.outer
    }

    /// Only the right and bottom strips of a stretched shadow have changed. The bounding
    /// box of those strips would upload every transparent pixel in the middle as well.
    pub fn show_edges(&mut self, at: (i32, i32), kept: Option<(i32, i32)>) {
        let (w, h) = self.outer;
        let Some((x, y)) = kept.filter(|&(x, y)| self.last == self.outer && x > 0 && y > 0) else {
            return self.show(Some(at), None);
        };
        if x < w {
            self.show(Some(at), Some((x, 0, w, h)));
        }
        if y < h {
            self.show((x >= w).then_some(at), Some((0, y, x.min(w), h)));
        }
    }

    /// Shows the pixels with the corner of the window at `at`. With `part`, only that has changed since the last time.
    pub fn show(&mut self, at: Option<(i32, i32)>, part: Option<(i32, i32, i32, i32)>) {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (size, from) = (SIZE { cx: self.outer.0, cy: self.outer.1 }, POINT::default());
        let at = at.map(|(x, y)| POINT { x, y });
        let part = part.filter(|_| self.outer == self.last).map(|(left, top, right, bottom)| RECT { left, top, right: right.min(self.outer.0), bottom: bottom.min(self.outer.1) });
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            pptDst: at.as_ref().map_or(std::ptr::null(), |p| p),
            psize: &size,
            hdcSrc: self.dc,
            pptSrc: &from,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: part.as_ref().map_or(std::ptr::null(), |r| r),
            ..Default::default()
        };
        // Everything the structure points to lives until this returns.
        let shown = unsafe { UpdateLayeredWindowIndirect(self.hwnd, &info) }.as_bool();
        self.last = if shown { self.outer } else { (0, 0) };
        if !shown && part.is_some() {
            self.show(at.map(|point| (point.x, point.y)), None);
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        SHADOWS.with_borrow_mut(|all| all.remove(&self.id()));
        PINS.with_borrow_mut(|all| all.remove(&self.id()));
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteDC(self.dc);
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_selection_uses_the_modifiers_sent_with_each_click() {
        for ctrl in [false, true] {
            for shift in [false, true] {
                let mut bits = 120usize << 16;
                if ctrl { bits |= MK_CONTROL.0 as usize; }
                if shift { bits |= MK_SHIFT.0 as usize; }
                let keys = mouse_mods(WPARAM(bits));
                assert_eq!((keys.ctrl, keys.shift), (ctrl, shift));
            }
        }
    }

    #[test]
    fn keys_mean_the_same_with_any_layout() {
        assert_eq!(key_of(b'C' as u16, true), Some(Key::Char('c')));
        assert_eq!(key_of(b'C' as u16, false), None, "without Ctrl it is a letter, and those come by themselves");
        assert_eq!((key_of(VK_OEM_4.0, true), key_of(VK_DELETE.0, false)), (Some(Key::Char('[')), Some(Key::Delete)));
    }

    #[test]
    fn resizing_in_steps_clears_vacated_strips_on_both_axes() {
        register();
        let mut s = Sheet::window().unwrap();
        let at = (-8700, -8700);
        for (i, (w, h)) in [(438, 343), (411, 399), (412, 333), (468, 489), (468, 464),
            (277, 288), (200, 202), (242, 178), (285, 290), (300, 290), (300, 268)].into_iter().enumerate()
        {
            assert!(s.resize(w, h, true));
            let (ow, oh) = s.outer;
            let surface = s.pixels();
            for (y, row) in surface.px.chunks_exact_mut(surface.stride as usize).take(oh as usize).enumerate() {
                let visible = if y < h as usize { w as usize } else { 0 };
                assert!(row[visible..ow as usize].iter().all(|p| *p == [0; 4]), "after step {i}, row {y}");
                row[..visible].fill([40, 42, 44, 80]);
            }
            let kept = match i { 4 => (ow, 80), 9 => (110, oh), _ => (60, 70) };
            s.show_edges(at, Some(kept));
            assert_eq!(s.last, s.outer);
        }
        assert!(!unsafe { IsWindowVisible(s.hwnd).as_bool() });
    }

    #[test]
    fn a_window_that_is_never_shown_can_be_drawn_and_goes_away() {
        register();
        let mut s = Sheet::window().unwrap();
        let shadow = Sheet::shadow(&s).unwrap();
        assert!(s.resize(300, 200, false) && s.resize(310, 200, false));
        let p = s.pixels();
        assert_eq!((p.w, p.h, p.stride, p.px.len()), (310, 200, 512, 512 * 256));
        p.px.fill([1, 2, 3, 255]);
        // Pulled smaller: what is left over is clear, and in the end the window has its size.
        assert!(s.resize(280, 190, true) && s.is_loose());
        let p = s.pixels();
        assert_eq!((p.px[279], p.px[280], p.px[190 * 512]), ([1, 2, 3, 255], [0; 4], [0; 4]));
        assert!(s.resize(280, 190, false) && !s.is_loose());
        s.show(Some((-9000, -9000)), None);
        s.show(None, Some((0, 0, 10, 10)));
        assert!(!unsafe { IsWindowVisible(s.hwnd).as_bool() || IsWindowVisible(shadow.hwnd).as_bool() });
        let h = s.hwnd;
        drop((shadow, s));
        assert!(!unsafe { IsWindow(Some(h)).as_bool() });
    }
}
