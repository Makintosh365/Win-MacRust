//! Tries out `win/snap.rs` on the real screen, with a window of its own: `cargo run --profile quick --example snap`
//!
//! Orchard has to be running. For some twenty seconds it takes the mouse, drags its window to the edges of the main
//! display and says whether the window went where it should. With `next 5` it only does so on the display to the right,
//! five times. As soon as somebody else moves the mouse it lets go and ends.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    trial::run(&std::env::args().skip(1).collect::<Vec<_>>());
}

#[cfg(windows)]
mod trial {
    use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, GetStockObject, HBRUSH, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, WHITE_BRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    /// The smallest width the window allows, in pixels.
    static LEAST: AtomicI32 = AtomicI32::new(300);

    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            if msg == WM_GETMINMAXINFO {
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize.x = LEAST.load(SeqCst);
                return LRESULT(0);
            }
            if msg == WM_DPICHANGED {
                // As every program does that knows of displays with other pixels.
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return LRESULT(0);
            }
            DefWindowProcW(h, msg, wp, lp)
        }
    }

    fn cursor() -> POINT {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        p
    }

    fn button(down: bool) {
        unsafe { mouse_event(if down { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP }, 0, 0, 0, 0) };
    }

    fn sleep(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    struct Hand(HWND);

    impl Hand {
        fn seen(&self) -> RECT {
            let mut r = RECT::default();
            let _ = unsafe { DwmGetWindowAttribute(self.0, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32) };
            r
        }

        fn size(&self) -> (i32, i32) {
            let r = self.seen();
            (r.right - r.left, r.bottom - r.top)
        }

        /// Moves the pointer there within this time.
        fn go(&self, x: i32, y: i32, ms: u64) {
            let (from, steps) = (cursor(), (ms / 7).max(1) as i32);
            for i in 1..=steps {
                let next = POINT { x: from.x + (x - from.x) * i / steps, y: from.y + (y - from.y) * i / steps };
                let _ = unsafe { SetCursorPos(next.x, next.y) };
                sleep(7);
                let now = cursor();
                if (now.x - next.x).abs() + (now.y - next.y).abs() > 12 {
                    button(false);
                    println!("somebody else moves the mouse: the end");
                    std::process::exit(1);
                }
            }
        }

        /// Takes the window by its title, a third of the way along it.
        fn take(&self) {
            let r = self.seen();
            self.go(r.left + (r.right - r.left) / 3, r.top + 20, 100);
            let there = unsafe { GetAncestor(WindowFromPoint(cursor()), GA_ROOT) };
            if there != self.0 {
                println!("another window is in front: the end");
                std::process::exit(1);
            }
            button(true);
            sleep(60);
        }

        fn home(&self, style: WINDOW_STYLE) {
            unsafe {
                SetWindowLongPtrW(self.0, GWL_STYLE, (style | WS_VISIBLE).0 as isize);
                let _ = SetWindowPos(self.0, Some(HWND_TOPMOST), 1100, 500, 1200, 800, SWP_FRAMECHANGED);
            }
            sleep(250);
        }
    }

    fn say(what: &str, good: bool, r: RECT) {
        println!("{} {what}: {},{} - {},{}", if good { "good " } else { "WRONG" }, r.left, r.top, r.right, r.bottom);
        if !good {
            // Whoever comes to the front in the middle of it ends the dragging, as with every window.
            let mut class = [0u16; 128];
            let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut class) };
            println!("      in front now: {}", String::from_utf16_lossy(&class[..n as usize]));
        }
    }

    pub fn run(args: &[String]) {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let (tell, told) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
                let class = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: instance,
                    lpszClassName: w!("OrchardSnapTrial"),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let h = CreateWindowExW(WS_EX_TOPMOST, class.lpszClassName, w!("Orchard: пробное окно"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 1100, 500, 1200, 800, None, None, Some(instance), None).unwrap();
                let _ = tell.send(h.0 as isize);
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            });
            let hand = Hand(HWND(told.recv().unwrap() as *mut _));
            sleep(500);
            let mut room = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut room).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let (wide, half, middle) = (GetSystemMetrics(SM_CXSCREEN), (room.right - room.left) / 2, room.top + (room.bottom - room.top) / 2);
            let back = cursor();
            let whole = WS_OVERLAPPEDWINDOW;

            if args.is_empty() {
                hand.home(whole);
                let size = hand.size();
                hand.take();
                hand.go(0, middle, 200);
                sleep(500);
                button(false);
                sleep(600);
                let r = hand.seen();
                say("left half", r == RECT { left: room.left, top: room.top, right: room.left + half, bottom: room.bottom }, r);

                hand.take();
                hand.go(hand.seen().left + half / 3 + 30, room.top + 60, 60);
                let start = Instant::now();
                let mut way = Vec::new();
                while start.elapsed() < Duration::from_millis(330) {
                    way.push(format!("{}:{}", start.elapsed().as_millis(), hand.size().1));
                    sleep(25);
                }
                hand.go(1500, 700, 150);
                sleep(80);
                let (r, p) = (hand.seen(), cursor());
                say("out of it, the size is back on the way", hand.size() == size && (r.left..r.right).contains(&p.x) && (r.top..r.top + 45).contains(&p.y), r);
                println!("      height by the millisecond: {}", way.join(" "));
                button(false);
                sleep(400);
                say("and stays after that", hand.size() == size && hand.seen() == r, hand.seen());

                hand.home(whole);
                hand.take();
                hand.go(0, middle, 200);
                sleep(60);
                button(false);
                sleep(500);
                say("let go before the frame shows", hand.size() == size, hand.seen());

                hand.home(whole);
                let from = hand.seen();
                hand.take();
                hand.go(0, middle, 200);
                sleep(500);
                keybd_event(VK_ESCAPE.0 as u8, 1, KEYBD_EVENT_FLAGS(0), 0);
                keybd_event(VK_ESCAPE.0 as u8, 1, KEYEVENTF_KEYUP, 0);
                sleep(300);
                button(false);
                sleep(500);
                say("escape", hand.seen() == from, hand.seen());

                hand.home(whole);
                LEAST.store(2300, SeqCst);
                hand.take();
                hand.go(0, 5, 300);
                sleep(500);
                button(false);
                sleep(900);
                let r = hand.seen();
                say("a wide one in the upper left corner", (r.left, r.top) == (0, room.top) && (r.bottom - middle).abs() <= 1 && r.right > 2200, r);
                LEAST.store(300, SeqCst);

                hand.home(WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU);
                let size = hand.size();
                hand.take();
                hand.go(0, middle, 200);
                sleep(500);
                button(false);
                sleep(500);
                say("one of a fixed size", hand.size() == size, hand.seen());
            }
            // With `next` only this, as often as asked.
            for _ in 0..args.get(1).and_then(|n| n.parse().ok()).unwrap_or(1) {
                let mut other = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let next = MonitorFromPoint(POINT { x: wide + 10, y: middle }, MONITOR_DEFAULTTONULL);
                if GetMonitorInfoW(next, &mut other).as_bool() {
                    let (all, work) = (other.rcMonitor, other.rcWork);
                    let centre = (work.left + work.right) / 2;
                    hand.home(whole);
                    let (size, dots) = (hand.size(), GetDpiForWindow(hand.0) as f32);
                    hand.take();
                    hand.go(all.right - 1, (all.top + all.bottom) / 2, 500);
                    sleep(500);
                    button(false);
                    sleep(900);
                    let r = hand.seen();
                    say("right half of the next display", r == RECT { left: centre, ..work }, r);
                    hand.take();
                    hand.go(centre, all.top + 300, 300);
                    sleep(500);
                    button(false);
                    sleep(400);
                    let k = GetDpiForWindow(hand.0) as f32 / dots;
                    let there = hand.size();
                    let same = |a: i32, b: i32| (a as f32 * k - b as f32).abs() <= 3.0;
                    say("out of that", same(size.0, there.0) && same(size.1, there.1), hand.seen());
                    println!("      {size:?} became {there:?}, {k:.3} times as large in pixels");
                }
            }

            let _ = SetCursorPos(back.x.min(wide - 1), back.y);
        }
    }
}
