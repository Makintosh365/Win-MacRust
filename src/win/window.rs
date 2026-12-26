//! Windows with a transparency of their own for every pixel, and what happens on them.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::gfx::canvas::Canvas;

/// Sent by the worker when it has news.
pub const WM_NEWS: u32 = WM_APP + 1;
/// Sent by Windows about the screen edges Orchard keeps free.
pub const WM_EDGE: u32 = WM_APP + 2;
/// Sent from outside to have a look at the Dock, which is not on pictures of the screen all the time.
pub const WM_PICTURE: u32 = WM_APP + 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Move,
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
    /// Notches, positive away from the user.
    Wheel(i32),
}

/// The keys that are held down with another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Something the mouse did on a window, at a point of the screen.
    Mouse(isize, Input, i32, i32),
    News,
    /// The displays or the theme changed.
    Display,
    /// Explorer started again and has forgotten everything about us.
    NewShell,
    Picture,
    Quit,
    /// A window that takes the keyboard was asked to close, for example in the list of Alt and Tab.
    Close(isize),
    /// A combination that `keys` has registered.
    HotKey(i32),
    // These only come from a window that takes the keyboard.
    /// A key by its number, as it goes down or repeats.
    Key(u16, Mods),
    Char(char),
    /// Another window has the keyboard now.
    Unfocused(isize),
    /// The wheel again, on any window and in parts of a notch: touchpads send very small ones.
    Scroll(isize, f32),
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The window on which the left button went down last, and the one on which it was let go again after that.
    static PRESSED: Cell<isize> = const { Cell::new(0) };
    static CLICKED: Cell<isize> = const { Cell::new(0) };
    /// How often a button went down on any of them, and on which one last.
    static PRESSES: Cell<(u32, isize)> = const { Cell::new((0, 0)) };
    /// The first half of a letter that comes in two.
    static HALF: Cell<u16> = const { Cell::new(0) };
    /// A window over which the pointer looks like something else than an arrow.
    static POINTER: Cell<(isize, PCWSTR)> = const { Cell::new((0, PCWSTR::null())) };
}

/// Gives the pointer another look over a window, from now on; `None` makes it an arrow again.
pub fn set_pointer(window: HWND, look: Option<PCWSTR>) {
    let new = look.map_or((0, PCWSTR::null()), |l| (window.0 as isize, l));
    // The arrow comes back by itself with the next step of the mouse: here it may be over another program already.
    if POINTER.replace(new) != new
        && let Some(l) = look
    {
        show_pointer(l);
    }
}

fn show_pointer(look: PCWSTR) {
    unsafe {
        if let Ok(c) = LoadCursorW(None, look) {
            SetCursor(Some(c));
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The layers of this thread are drawn but never shown.
    pub static UNSEEN: Cell<bool> = const { Cell::new(false) };
}

/// WM_MOUSELEAVE wakes MsgWaitForMultipleObjectsEx even if there is no further WM_MOUSEMOVE for us.
pub fn watch_leave(hwnd: HWND, on_window: bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
    #[cfg(test)]
    if UNSEEN.get() { return true; }
    if !on_window { return false; }
    let mut event = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    unsafe { TrackMouseEvent(&mut event) }.is_ok()
}

fn show_window(hwnd: HWND) {
    #[cfg(test)]
    if UNSEEN.get() {
        return;
    }
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
}

/// The window of this thread that was clicked on since the last time this was asked, or 0. A quick click begins and ends
/// between two looks at the button.
pub fn take_click() -> isize {
    CLICKED.replace(0)
}

/// How often a button of the mouse went down on windows of this thread, and on which one last. A tap can begin and end
/// between two looks at the button, but it is counted here.
pub fn presses() -> (u32, isize) {
    PRESSES.get()
}

pub fn take_events() -> Vec<Event> {
    EVENTS.with_borrow_mut(std::mem::take)
}

fn push(e: Event) {
    // A window procedure can be entered while events are being taken, or while the thread is ending: then this one is
    // simply lost, never a crash.
    let _ = EVENTS.try_with(|v| {
        if let Ok(mut v) = v.try_borrow_mut() {
            // Windows tells every window of Orchard about these, and once is enough.
            if !(matches!(e, Event::NewShell | Event::Display | Event::News) && v.contains(&e)) {
                v.push(e);
            }
        }
    });
}

/// Whether a window takes the keyboard: all but one never do.
fn has_keyboard(hwnd: HWND) -> bool {
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_NOACTIVATE.0 as isize == 0 }
}

/// A piece of what is typed. Backspace and the like also come as letters, but they are keys.
fn typed(unit: u16) {
    let letter = match unit {
        0xd800..=0xdbff => return HALF.set(unit),
        0xdc00..=0xdfff => char::decode_utf16([HALF.take(), unit]).next().and_then(Result::ok),
        _ => char::from_u32(unit as u32),
    };
    if let Some(c) = letter.filter(|c| !c.is_control()) {
        push(Event::Char(c));
    }
}

/// This bit says that a key is only repeated.
const WAS_DOWN: isize = 1 << 30;

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mouse = |input: Input| {
        let mut p = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
        if !matches!(input, Input::Wheel(_)) {
            let _ = unsafe { ClientToScreen(hwnd, &mut p) };
        }
        let id = hwnd.0 as isize;
        if matches!(input, Input::LeftDown | Input::RightDown) {
            PRESSES.set((PRESSES.get().0.wrapping_add(1), id));
        }
        match input {
            Input::LeftDown => PRESSED.set(id),
            Input::LeftUp if PRESSED.replace(0) == id => CLICKED.set(id),
            _ => {}
        }
        push(Event::Mouse(id, input, p.x, p.y));
    };
    if msg == NEW_SHELL.load(Relaxed) && msg != 0 {
        push(Event::NewShell);
        return LRESULT(0);
    }
    match msg {
        WM_SETCURSOR if lp.0 & 0xffff == HTCLIENT as isize && POINTER.get().0 == hwnd.0 as isize => {
            show_pointer(POINTER.get().1);
            return LRESULT(1);
        }
        WM_MOUSEMOVE => mouse(Input::Move),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => mouse(Input::LeftDown),
        WM_LBUTTONUP => mouse(Input::LeftUp),
        WM_RBUTTONDOWN => mouse(Input::RightDown),
        WM_RBUTTONUP => mouse(Input::RightUp),
        WM_MOUSEWHEEL => {
            let by = (wp.0 >> 16) as i16;
            push(Event::Scroll(hwnd.0 as isize, by as f32 / 120.0));
            if !has_keyboard(hwnd) {
                mouse(Input::Wheel(by as i32 / 120));
            }
        }
        WM_MOUSEACTIVATE if !has_keyboard(hwnd) => return LRESULT(MA_NOACTIVATE as isize),
        WM_HOTKEY => push(Event::HotKey(wp.0 as i32)),
        // Enter decides something. While it is still down from the last thing it must not decide the next one too, such as
        // the question that has come of it.
        WM_KEYDOWN | WM_SYSKEYDOWN if wp.0 == VK_RETURN.0 as usize && lp.0 & WAS_DOWN != 0 => {}
        WM_KEYDOWN | WM_SYSKEYDOWN => push(Event::Key(wp.0 as u16, super::spotlight::mods())),
        WM_CHAR => typed(wp.0 as u16),
        // Else Alt would wait for the letter of a menu, and Alt+F4 would end all of Orchard.
        WM_SYSKEYUP | WM_SYSCHAR | WM_SYSDEADCHAR => {}
        WM_SYSCOMMAND if wp.0 & 0xfff0 == SC_KEYMENU as usize => {}
        WM_ACTIVATE => {
            if wp.0 & 0xffff == WA_INACTIVE as usize {
                push(Event::Unfocused(hwnd.0 as isize));
            }
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_NEWS => push(Event::News),
        WM_PICTURE => push(Event::Picture),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => push(Event::Display),
        WM_CLOSE if has_keyboard(hwnd) => push(Event::Close(hwnd.0 as isize)),
        WM_CLOSE => push(Event::Quit),
        // Zero: someone has called the shutdown off. Else there may be no time left once this returns, and the
        // taskbar would hide by itself after the next start.
        WM_ENDSESSION if wp.0 != 0 => {
            if let Some(before) = super::shell::saved_state() {
                super::shell::restore(before);
            }
            push(Event::Quit);
        }
        WM_ENDSESSION => {}
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// The number of the message with which a new Explorer introduces itself.
static NEW_SHELL: AtomicU32 = AtomicU32::new(0);

pub const CLASS: PCWSTR = w!("OrchardLayer");

pub fn register() {
    unsafe {
        NEW_SHELL.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
    }
}

/// A window that shows exactly what is on a canvas.
pub struct Layer {
    pub hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut [u8; 4],
    size: (i32, i32),
    shown: bool,
    alpha: u8,
    /// It stays above all ordinary windows.
    top: bool,
}

impl Layer {
    pub fn new(title: PCWSTR) -> windows::core::Result<Layer> {
        Layer::with(title, WS_EX_NOACTIVATE)
    }

    /// One that can take the keyboard. It only does with `take_keyboard`.
    pub fn with_keyboard(title: PCWSTR) -> windows::core::Result<Layer> {
        Layer::with(title, WINDOW_EX_STYLE(0))
    }

    /// One that lies among the ordinary windows, wherever it is put.
    pub fn among_others(title: PCWSTR) -> windows::core::Result<Layer> {
        let mut l = Layer::with(title, WS_EX_NOACTIVATE)?;
        l.top = false;
        unsafe { SetWindowPos(l.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)? };
        Ok(l)
    }

    /// A window like those of any program, right above `under` and always together with it.
    pub fn application(title: &HSTRING, under: &Layer) -> windows::core::Result<Layer> {
        let mut l = Layer::with(PCWSTR(title.as_ptr()), WS_EX_APPWINDOW)?;
        l.top = false;
        unsafe {
            let ex = GetWindowLongPtrW(l.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(l.hwnd, GWL_EXSTYLE, ex & !(WS_EX_TOOLWINDOW.0 as isize));
            SetWindowLongPtrW(l.hwnd, GWLP_HWNDPARENT, under.id());
            // The icon of the program, for Alt and Tab.
            if let Ok(icon) = LoadIconW(Some(GetModuleHandleW(None)?.into()), PCWSTR(std::ptr::without_provenance(1))) {
                SendMessageW(l.hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
            }
            SetWindowPos(l.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED)?;
        }
        Ok(l)
    }

    fn with(title: PCWSTR, more: WINDOW_EX_STYLE) -> windows::core::Result<Layer> {
        unsafe {
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | more;
            let instance = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(ex, CLASS, title, WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)?;
            let dc = CreateCompatibleDC(None);
            Ok(Layer { hwnd, dc, bitmap: HBITMAP::default(), bits: std::ptr::null_mut(), size: (0, 0), shown: false, alpha: 255, top: true })
        }
    }

    pub fn id(&self) -> isize {
        self.hwnd.0 as isize
    }

    fn resize(&mut self, w: i32, h: i32) -> bool {
        if self.size == (w, h) {
            return true;
        }
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(new) = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return false };
            SelectObject(self.dc, new.into());
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            (self.bitmap, self.bits, self.size) = (new, bits.cast(), (w, h));
        }
        true
    }

    /// Puts the canvas on the screen with its corner at `x`, `y`.
    pub fn show(&mut self, c: &Canvas, x: i32, y: i32) {
        self.show_rows(c, x, y, 0, c.h);
    }

    /// Shows only `rows` rows of the canvas from row `first` on, for what is partly beyond the edge of the screen: there
    /// may be another display.
    pub fn show_rows(&mut self, c: &Canvas, x: i32, y: i32, first: i32, rows: i32) {
        if self.update(c, x, y, first, rows) {
            self.appear();
        }
    }

    /// Shows only the columns from `first` on, as `show_rows` does with rows: for what is partly beyond an edge at the side.
    pub fn show_columns(&mut self, c: &Canvas, x: i32, y: i32, first: i32, columns: i32) {
        if columns <= 0 {
            return self.hide();
        }
        if first < 0 || first + columns > c.w || !self.resize(c.w, c.h) || self.bits.is_null() {
            return;
        }
        unsafe {
            // As in `update`, just that Windows takes a part of every row.
            std::ptr::copy_nonoverlapping(c.px.as_ptr(), self.bits, c.px.len());
            let (at, size, from) = (POINT { x, y }, SIZE { cx: columns, cy: c.h }, POINT { x: first, y: 0 });
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), Some(self.dc), Some(&from), COLORREF(0), Some(&self.blend()), ULW_ALPHA);
        }
        self.appear();
    }

    fn appear(&mut self) {
        if !self.shown {
            show_window(self.hwnd);
            self.shown = true;
            // Another window may have come to the top while this one was away.
            self.raise();
        }
    }

    /// The same when only `rows` of them from row `first` on are others than the last time, in the same place: that is all
    /// that is copied then, and all that Windows looks at.
    pub fn show_changed(&mut self, c: &Canvas, x: i32, y: i32, first: i32, rows: i32) {
        let (first, end) = (first.clamp(0, c.h), (first + rows).clamp(0, c.h));
        if !self.shown || self.size != (c.w, c.h) || self.bits.is_null() || first >= end {
            return self.show(c, x, y);
        }
        let began = std::time::Instant::now();
        unsafe {
            let part = &c.px[(first * c.w) as usize..(end * c.w) as usize];
            std::ptr::copy_nonoverlapping(part.as_ptr(), self.bits.add((first * c.w) as usize), part.len());
            let (blend, at, size, from) = (self.blend(), POINT { x, y }, SIZE { cx: c.w, cy: c.h }, POINT::default());
            let dirty = RECT { left: 0, top: first, right: c.w, bottom: end };
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                pptDst: &at,
                psize: &size,
                hdcSrc: self.dc,
                pptSrc: &from,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &dirty,
                ..Default::default()
            };
            // Everything the structure points to lives until this returns.
            if !UpdateLayeredWindowIndirect(self.hwnd, &info).as_bool() {
                self.show(c, x, y);
            }
        }
        super::trace::note("a part of a large window: to the display", began);
    }

    /// Gives Windows the picture for the window, whether that can be seen or not.
    fn update(&mut self, c: &Canvas, x: i32, y: i32, first: i32, rows: i32) -> bool {
        let began = std::time::Instant::now();
        if !self.resize(c.w, c.h) || self.bits.is_null() || rows <= 0 || first < 0 || first + rows > c.h {
            return false;
        }
        unsafe {
            // The bitmap was made for exactly this size, and GDI is done with it after the last update.
            let part = &c.px[(first * c.w) as usize..((first + rows) * c.w) as usize];
            std::ptr::copy_nonoverlapping(part.as_ptr(), self.bits.add((first * c.w) as usize), part.len());
            let blend = self.blend();
            let (at, size, from) = (POINT { x, y }, SIZE { cx: c.w, cy: rows }, POINT { x: 0, y: first });
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), Some(self.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
        if c.px.len() > 1_000_000 {
            super::trace::note("a large window: to the display", began);
        }
        true
    }

    fn blend(&self) -> BLENDFUNCTION {
        BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: self.alpha, AlphaFormat: AC_SRC_ALPHA as u8 }
    }

    /// How solid all of it is. The picture stays as it is, so that this costs next to nothing.
    pub fn set_alpha(&mut self, alpha: u8) {
        if std::mem::replace(&mut self.alpha, alpha) != alpha && self.shown {
            let _ = unsafe { UpdateLayeredWindow(self.hwnd, None, None, None, None, None, COLORREF(0), Some(&self.blend()), ULW_ALPHA) };
        }
    }

    /// Windows allows this to whoever got the last click or key, which is why Orchard is being shown.
    pub fn take_keyboard(&self) {
        #[cfg(test)]
        if UNSEEN.get() {
            return;
        }
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub fn hide(&mut self) {
        if self.shown {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.shown = false;
        }
    }

    /// From now on the mouse reaches what lies behind.
    pub fn let_clicks_through(&self) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
        }
    }

    /// Back above windows that came to the top after it.
    pub fn raise(&self) {
        if self.shown && self.top {
            let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            if !super::carry::keeps(self.hwnd) {
                let _ = DestroyWindow(self.hwnd);
            }
            let _ = DeleteDC(self.dc);
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
        }
    }
}

/// What is on the screen in a rectangle now.
pub fn capture(x: i32, y: i32, w: i32, h: i32) -> Vec<[u8; 4]> {
    let mut px = vec![[128, 128, 128, 255u8]; (w * h) as usize];
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap.into());
        let copied = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY).is_ok();
        SelectObject(dc, old);
        if copied {
            read_bitmap(dc, bitmap, w, h, &mut px);
        }
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
    px
}

/// The upper right corner of a window, `w` and `h` pixels large, also of one that lies behind others. `right` and `top` are
/// how far the part that is seen begins from the edges of the window as Windows counts them.
pub fn portrait(window: HWND, size: (i32, i32), (right, top): (i32, i32), (w, h): (i32, i32)) -> Option<Vec<[u8; 4]>> {
    use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, size.0, size.1);
        let old = SelectObject(dc, bitmap.into());
        // With 2 also what is drawn by the graphics card.
        let printed = PrintWindow(window, dc, PRINT_WINDOW_FLAGS(2)).as_bool();
        let part = CreateCompatibleBitmap(screen, w, h);
        let small = CreateCompatibleDC(Some(screen));
        let older = SelectObject(small, part.into());
        let copied = BitBlt(small, 0, 0, w, h, Some(dc), size.0 - right - w, top, SRCCOPY).is_ok();
        SelectObject(small, older);
        SelectObject(dc, old);
        let mut px = vec![[0; 4]; (w * h) as usize];
        let read = printed && copied && read_bitmap(small, part, w, h, &mut px);
        for b in [bitmap, part] {
            let _ = DeleteObject(b.into());
        }
        for d in [dc, small] {
            let _ = DeleteDC(d);
        }
        ReleaseDC(None, screen);
        read.then_some(px)
    }
}

/// Copies a GDI bitmap into `px`, top row first.
pub fn read_bitmap(dc: HDC, bitmap: HBITMAP, w: i32, h: i32, px: &mut [[u8; 4]]) -> bool {
    assert!(px.len() >= (w * h) as usize);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe { GetDIBits(dc, bitmap, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) == h }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_RETURN};

    use super::*;

    #[test]
    fn letters_come_whole_and_keys_are_no_letters() {
        take_events();
        for unit in "я".encode_utf16().chain([8, 13, 27, 127]).chain("𝄞".encode_utf16()).chain([0xdd1e]) {
            typed(unit);
        }
        assert_eq!(take_events(), [Event::Char('я'), Event::Char('𝄞')]);
    }

    #[test]
    fn enter_that_is_still_held_decides_nothing_more() {
        register();
        take_events();
        let layer = Layer::with_keyboard(w!("Orchard Test")).unwrap();
        let key = |vk: VIRTUAL_KEY, again: bool| unsafe { SendMessageW(layer.hwnd, WM_KEYDOWN, Some(WPARAM(vk.0 as usize)), Some(LPARAM(if again { 1 << 30 } else { 0 }))) };
        key(VK_RETURN, false);
        // This is what Windows sends for as long as the key is down, also to a question that has only just come.
        (0..5).for_each(|_| _ = key(VK_RETURN, true));
        (0..2).for_each(|i| _ = key(VK_DOWN, i > 0));
        let seen: Vec<u16> = take_events().iter().map(|e| if let Event::Key(vk, _) = e { *vk } else { 0 }).collect();
        assert_eq!(seen, [VK_RETURN.0, VK_DOWN.0, VK_DOWN.0], "the arrows do repeat");
    }

    #[test]
    fn keys_reach_the_window_and_never_end_orchard() {
        register();
        take_events();
        let (layer, dock) = (Layer::with_keyboard(w!("Orchard Test")).unwrap(), Layer::new(w!("Orchard Test")).unwrap());
        assert!(has_keyboard(layer.hwnd) && !has_keyboard(dock.hwnd));
        // Neither of them is ever shown: the messages go straight to the procedure.
        let send = |h: HWND, msg: u32, wp: usize| unsafe { SendMessageW(h, msg, Some(WPARAM(wp)), Some(LPARAM(0))).0 };
        for (msg, wp) in [(WM_SYSKEYDOWN, 0x73), (WM_SYSCHAR, 0x73), (WM_SYSKEYUP, 0x12), (WM_SYSCOMMAND, SC_KEYMENU as usize), (WM_KEYDOWN, 0x26), (WM_CHAR, 'ы' as usize), (WM_HOTKEY, 7), (WM_MOUSEWHEEL, 30 << 16)] {
            assert_eq!(send(layer.hwnd, msg, wp), 0);
        }
        send(layer.hwnd, WM_ACTIVATE, WA_INACTIVE as usize);
        assert_eq!(send(dock.hwnd, WM_MOUSEACTIVATE, 0), MA_NOACTIVATE as isize);
        let seen = take_events();
        assert!(matches!(seen[..], [Event::Key(0x73, _), Event::Key(0x26, _), Event::Char('ы'), Event::HotKey(7), Event::Scroll(_, n), Event::Unfocused(h)] if n == 0.25 && h == layer.id()), "{seen:?}");
    }

    /// Clicks find what `catch_clicks` has left on the picture, but not once all of the window is made paler with
    /// `set_alpha`: that is why a menu bar that is not in use is drawn pale instead. A small window appears in the upper
    /// left corner of every display for a moment:
    /// `cargo test --profile quick --lib -- --ignored --nocapture clicks_fall_through_a_pale_window`
    #[test]
    #[ignore = "shows a small window for a moment"]
    fn clicks_fall_through_a_pale_window() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        register();
        for d in super::super::displays::list(true) {
            let mut layer = Layer::new(w!("Orchard Test")).unwrap();
            let mut c = Canvas::new(24, 24);
            c.catch_clicks(crate::gfx::canvas::Rect::new(0.0, 0.0, 24.0, 12.0));
            let (x, y) = (d.origin.0 + 40, d.origin.1 + 80);
            for (alpha, found) in [(255, true), (115, false)] {
                layer.set_alpha(alpha);
                layer.show(&c, x, y);
                let at = |dy: i32| unsafe { WindowFromPoint(POINT { x: x + 5, y: y + dy }) } == layer.hwnd;
                assert_eq!((at(5), at(18)), (found, false), "{:?} at {alpha}", d.origin);
            }
        }
    }

    /// How long Windows takes for the picture of a window as large as the panel of Spotlight; the window is never shown:
    /// `cargo test --release --lib -- --ignored --nocapture how_long_a_picture_takes`
    #[test]
    #[ignore]
    fn how_long_a_picture_takes() {
        register();
        let mut layer = Layer::with_keyboard(w!("Orchard Test")).unwrap();
        let mut c = Canvas::new(1080, 1107);
        c.px.fill([90, 90, 90, 200]);
        let mut times: Vec<f64> = (0..200)
            .map(|_| {
                let t = std::time::Instant::now();
                assert!(layer.update(&c, 0, 0, 0, 1107));
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("1080x1107: {:.2} ms at best, {:.2} usually", times[0], times[100]);
        assert!(!unsafe { IsWindowVisible(layer.hwnd) }.as_bool());
    }
}
