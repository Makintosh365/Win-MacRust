//! Tries the three buttons on a window of its own, all other windows are left alone:
//! `cargo run --profile quick --example corner -- [lag|dock [whole] [bare|all] [early]|switch|place|stay [seconds]] [second]`
//!
//! `lag` moves the window to and fro as quickly as a hand does, films the screen and tells how far the buttons are from
//! where they belong in every picture. `dock` lets it fly into the Dock and back three times and tells for every picture
//! whether the buttons of Windows were seen in between: `o` ours, `W` those of Windows, `-` none. `switch` brings two
//! windows to the front in turns and looks for the same (Orchard must not run then). `place` gives the window the whole
//! display, its left half and the right one, and saves pictures of the way. `stay` leaves the window there to be clicked on and says what it is told.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|b| b == a);
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    match args.first().map(String::as_str) {
        Some("place") => trial::place(),
        Some("switch") => trial::switch(!has("bare"), has("hidden")),
        Some("--own") => own::show(has("front"), has("two"), args.iter().filter_map(|a| a.parse().ok()).next().unwrap_or(20)),
        Some("delay") => trial::delay(),
        Some("dock") => trial::dock(has("whole"), !has("bare"), has("all"), has("early")),
        Some("stay") => trial::stay(args.iter().filter_map(|a| a.parse().ok()).next().unwrap_or(40)),
        // How many milliseconds there are between two words of the mouse: 8 for an ordinary one, 1 for one made for games.
        _ => trial::lag(has("second"), args.iter().filter_map(|a| a.parse().ok()).next().unwrap_or(1)),
    }
}

/// The window, in a process of its own as the windows of other programs are.
#[cfg(windows)]
mod own {
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    pub const CLASS: PCWSTR = w!("OrchardTrial");
    pub const TITLE: PCWSTR = w!("Orchard: пробное окно");
    pub const SECOND: PCWSTR = w!("Orchard: второе пробное окно");

    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_PAINT => {
                    let mut p = PAINTSTRUCT::default();
                    let dc = BeginPaint(h, &mut p);
                    let mut all = RECT::default();
                    let _ = GetClientRect(h, &mut all);
                    // Magenta: nothing else on the screen has this colour.
                    let b = CreateSolidBrush(COLORREF(0xff00ff));
                    FillRect(dc, &all, b);
                    let _ = DeleteObject(b.into());
                    let _ = EndPaint(h, &p);
                    return LRESULT(0);
                }
                WM_DESTROY => PostQuitMessage(0),
                // Only who is in front already may put another window there.
                WM_APP => {
                    let _ = SetForegroundWindow(h);
                    return LRESULT(0);
                }
                WM_SYSCOMMAND => println!("the window was told: {}", match wp.0 as u32 & 0xfff0 {
                    SC_CLOSE => "close",
                    SC_MINIMIZE => "minimize",
                    SC_RESTORE => "restore",
                    SC_MAXIMIZE => "maximize",
                    SC_MOVE => "move",
                    _ => "something else",
                }),
                WM_SIZE => println!("the window is {}", ["as large as it was made", "minimized", "maximized"].get(wp.0).unwrap_or(&"")),
                WM_EXITSIZEMOVE => println!("the window was dragged"),
                _ => {}
            }
            DefWindowProcW(h, msg, wp, lp)
        }
    }

    pub fn show(front: bool, two: bool, seconds: u32) {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), hIcon: LoadIconW(None, IDI_INFORMATION).unwrap_or_default(), ..Default::default() });
            let ex = if front { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_APPWINDOW };
            let h = CreateWindowExW(ex, CLASS, TITLE, WS_OVERLAPPEDWINDOW, 300, 300, 900, 420, None, None, Some(instance), None).unwrap();
            let _ = ShowWindow(h, if front { SW_SHOWNORMAL } else { SW_SHOWNOACTIVATE });
            if two {
                let other = CreateWindowExW(ex, CLASS, SECOND, WS_OVERLAPPEDWINDOW, 240, 360, 900, 420, None, None, Some(instance), None).unwrap();
                let _ = ShowWindow(other, SW_SHOWNORMAL);
            }
            // Never longer than this, whatever becomes of the one who started it.
            let end = SetTimer(None, 0, seconds * 1000, None);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.message == WM_TIMER && m.hwnd.is_invalid() && m.wParam.0 == end {
                    break;
                }
                DispatchMessageW(&m);
            }
        }
    }
}

#[cfg(windows)]
mod trial {
    use std::process::{Child, Command};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use orchard::win::corner::Corners;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::Interface;

    use super::own;

    struct Helper(Child);

    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn pause(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn open(front: bool, seconds: u32) -> (Helper, HWND) {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.arg("--own").arg(seconds.to_string());
        if front {
            c.arg("front");
        }
        let child = Helper(c.spawn().unwrap());
        let h = (0..100).find_map(|_| { pause(20); unsafe { FindWindowW(own::CLASS, own::TITLE) }.ok() }).expect("the window did not open");
        (child, h)
    }

    /// The windows around this one, from above, as far as they say something about the order.
    fn order(h: HWND) {
        let name = |w: HWND| {
            let mut b = [0u16; 64];
            let n = unsafe { GetClassNameW(w, &mut b) } as usize;
            let top = unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
            format!("{}{}", String::from_utf16_lossy(&b[..n]), if top { " (on top)" } else { "" })
        };
        let above: Vec<String> = std::iter::successors(Some(h), |h| unsafe { GetWindow(*h, GW_HWNDPREV) }.ok()).skip(1).take(3).map(name).collect();
        println!("right above {}: {above:?}", name(h));
    }

    pub fn stay(seconds: u32) {
        let (_child, h) = open(true, seconds);
        let _corners = Corners::start(None, Some(h.0 as isize));
        pause(800);
        order(h);
        let start = Instant::now();
        while start.elapsed().as_secs() < seconds as u64 && unsafe { IsWindow(Some(h)) }.as_bool() {
            pause(100);
        }
    }

    /// The time of a picture, where the window begins on it and where the first button does.
    type Seen = (f32, Option<i32>, Option<i32>);

    fn film(stop: Arc<AtomicBool>, second: bool, area: RECT) -> windows::core::Result<Vec<Seen>> {
        let (w, h) = ((area.right - area.left) as usize, (area.bottom - area.top) as usize);
        pictures(stop, second, area, |px| {
            let first = |rows: std::ops::Range<usize>, is: &dyn Fn([u8; 4]) -> bool| (0..w).find(|x| rows.clone().step_by(3).any(|y| is(px(*x, y)))).map(|x| x as i32);
            // The window does not have the keyboard, so the buttons are grey.
            let grey = |p: [u8; 4]| [[0x4c, 0x4a, 0x4a], [0xc9, 0xc6, 0xc6]].iter().any(|g: &[u8; 3]| (0..3).all(|i| p[i].abs_diff(g[i]) < 2));
            let red = (0..w - 8).find(|x| (0..h * 2 / 3).step_by(3).any(|y| (*x..x + 8).all(|x| grey(px(x, y))))).map(|x| x as i32);
            // Its upper part is the title, the lower one what is painted in the window.
            (first(h - 4..h, &|p| p[2] > 250 && p[1] < 5 && p[0] > 250), red)
        })
        .map(|v| v.into_iter().map(|(t, (a, b))| (t, a, b)).collect())
    }

    /// Looks at a part of every picture of the display.
    fn pictures<T>(stop: Arc<AtomicBool>, second: bool, area: RECT, look: impl Fn(&dyn Fn(usize, usize) -> [u8; 4]) -> T) -> windows::core::Result<Vec<(f32, T)>> {
        unsafe {
            let adapter = CreateDXGIFactory1::<IDXGIFactory1>()?.EnumAdapters1(0)?;
            let output = (0..).map_while(|i| adapter.EnumOutputs(i).ok()).find(|o| o.GetDesc().is_ok_and(|d| (d.DesktopCoordinates.left != 0) == second)).ok_or(E_FAIL)?;
            let d = output.GetDesc()?.DesktopCoordinates;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.ok_or(E_FAIL)?, context.ok_or(E_FAIL)?);
            let pictures = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            let (w, h) = ((area.right - area.left) as usize, (area.bottom - area.top) as usize);
            let desc = D3D11_TEXTURE2D_DESC { Width: w as u32, Height: h as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut copy = None;
            device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = copy.ok_or(E_FAIL)?;
            let (start, mut found) = (Instant::now(), Vec::new());
            while !stop.load(Relaxed) {
                let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
                if pictures.AcquireNextFrame(50, &mut info, &mut picture).is_err() {
                    continue;
                }
                if info.LastPresentTime != 0
                    && let Some(p) = picture
                {
                    let from = D3D11_BOX { left: (area.left - d.left) as u32, top: (area.top - d.top) as u32, front: 0, right: (area.right - d.left) as u32, bottom: (area.bottom - d.top) as u32, back: 1 };
                    context.CopySubresourceRegion(&copy, 0, 0, 0, 0, &p.cast::<ID3D11Texture2D>()?, 0, Some(&from));
                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                    context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                    let px = |x: usize, y: usize| *m.pData.cast::<u8>().add(y * m.RowPitch as usize).cast::<[u8; 4]>().add(x);
                    let seen = look(&px);
                    context.Unmap(&copy, 0);
                    found.push((start.elapsed().as_secs_f32(), seen));
                }
                pictures.ReleaseFrame()?;
            }
            Ok(found)
        }
    }

    pub fn place() {
        use orchard::ui::full::Tile;
        use orchard::ui::genie::Effect;
        use orchard::win::{genie::{Ask, Genie}, snap};
        let (_child, h) = open(true, 25);
        let id = h.0 as isize;
        let genie = Genie::start(Effect::Genie, Vec::new());
        let hand = genie.as_ref().map(Genie::hand);
        let _snap = snap::Snap::start(hand.clone());
        let _corners = Corners::start(hand.clone(), Some(id));
        pause(1200);
        let (w, down) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        const STEP: usize = 8;
        let (wide, high) = (w as usize / STEP, down as usize / STEP);
        for (name, tile) in [("fill", None), ("back", None), ("left", Some(Tile::Left)), ("right", Some(Tile::Right))] {
            if let Some(h) = &hand {
                h.send(Ask::Hover(id));
            }
            pause(300);
            let stop = Arc::new(AtomicBool::new(false));
            let camera = {
                let stop = stop.clone();
                std::thread::spawn(move || pictures(stop, false, RECT { left: 0, top: 0, right: w, bottom: down }, |px| (0..high).flat_map(|y| (0..wide).map(move |x| (x, y))).map(|(x, y)| px(x * STEP, y * STEP)).collect::<Vec<_>>()))
            };
            pause(80);
            orchard::win::trace::take();
            snap::put(id, tile);
            pause(650);
            stop.store(true, Relaxed);
            print!("{name}\n{}", orchard::win::trace::summary(&orchard::win::trace::take()));
            let Ok(all) = camera.join().unwrap() else { println!("nothing was filmed"); continue };
            // Only where the pictures differ from one another.
            let new: Vec<&Vec<[u8; 4]>> = all.windows(2).filter(|p| p[0].1 != p[1].1).map(|p| &p[1].1).collect();
            let (columns, chosen) = (5, new.iter().step_by((new.len() / 20).max(1)).take(20).collect::<Vec<_>>());
            let mut rgb = vec![0u8; wide * columns * high * chosen.len().div_ceil(columns) * 3];
            for (n, px) in chosen.iter().enumerate() {
                for (i, p) in px.iter().enumerate() {
                    let at = ((n / columns * high + i / wide) * wide * columns + n % columns * wide + i % wide) * 3;
                    rgb[at..at + 3].copy_from_slice(&[p[2], p[1], p[0]]);
                }
            }
            let file = format!("target/preview/place-{name}.png");
            std::fs::create_dir_all("target/preview").unwrap();
            image::save_buffer(&file, &rgb, (wide * columns) as u32, (high * chosen.len().div_ceil(columns)) as u32, image::ColorType::Rgb8).unwrap();
            println!("{} different pictures, {file}", new.len());
        }
    }

    /// Without `circles` the buttons of Windows must be seen every time: that proves the test. With `hidden` the second
    /// window has never been in sight before the first turn.
    pub fn switch(circles: bool, hidden: bool) {
        let mut c = Command::new(std::env::current_exe().unwrap());
        let _child = Helper(c.args(["--own", "20", "front", "two"]).spawn().unwrap());
        let find = |t| (0..100).find_map(|_| { pause(20); unsafe { FindWindowW(own::CLASS, t) }.ok() }).expect("the window did not open");
        let both = [find(own::TITLE), find(own::SECOND)];
        if hidden {
            let _ = unsafe { PostMessageW(Some(both[0]), WM_APP, WPARAM(0), LPARAM(0)) };
            pause(300);
        }
        let _corners = circles.then(|| Corners::start(None, None));
        pause(if hidden { 3000 } else { 1500 });
        let k = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(both[0]) } as f32 / 96.0;
        // The corner of the first window is always in sight, that of the second one only while it is in front.
        let frames = both.map(|h| {
            let mut r = RECT::default();
            let _ = unsafe { windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32) };
            r
        });
        let area = RECT { left: frames[1].right - (150.0 * k) as i32, top: frames[0].top, right: frames[0].right, bottom: frames[1].top + (30.0 * k) as i32 };
        let (stop, start) = (Arc::new(AtomicBool::new(false)), Instant::now());
        let camera = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                pictures(stop, false, area, |px| {
                    frames.map(|f| {
                        let at = |from_right: f32, down: f32| px(((f.right - area.left) as f32 - from_right * k) as usize, ((f.top - area.top) as f32 + down * k) as usize);
                        let title = at(85.0, 14.0);
                        // The line to minimize is far to the left of all of ours.
                        (0..56).any(|x| (8..22).any(|y| { let p = at(108.0 + x as f32 * 0.25, y as f32); (0..3).any(|c| p[c].abs_diff(title[c]) > 60) }))
                    })
                })
            })
        };
        pause(100);
        let mut turns = Vec::new();
        for n in 0..40 {
            let n = n + hidden as usize;
            turns.push((n % 2, start.elapsed().as_secs_f32()));
            let _ = unsafe { PostMessageW(Some(both[n % 2]), WM_APP, WPARAM(0), LPARAM(0)) };
            pause(230);
        }
        stop.store(true, Relaxed);
        match camera.join().unwrap() {
            Err(e) => println!("nothing was filmed: {e}"),
            Ok(all) => {
                for w in 0..2 {
                    let seen: Vec<usize> = turns.iter().filter(|t| t.0 == w).map(|t| all.iter().filter(|a| a.0 >= t.1 && a.0 < t.1 + 0.22 && a.1[w]).count()).collect();
                    println!("window {}: the buttons of Windows were seen after {} of {} turns, on so many pictures: {seen:?}", w + 1, seen.iter().filter(|n| **n > 0).count(), seen.len());
                }
            }
        }
        print!("{}", orchard::win::trace::summary(&orchard::win::trace::take()));
    }

    /// `whole` fills the display, `circles` puts them on the window, `all` on those of others too.
    pub fn dock(whole: bool, circles: bool, all: bool, early: bool) {
        use orchard::gfx::canvas::Rect;
        use orchard::ui::genie::Effect;
        use orchard::win::genie::{Ask, Genie, program_of};
        let (_child, h) = open(true, 25);
        let id = h.0 as isize;
        let Some(genie) = Genie::start(Effect::Genie, Vec::new()) else { return println!("no graphics card can do this") };
        let _corners = circles.then(|| Corners::start(Some(genie.hand()), (!all).then_some(id)));
        if whole {
            let _ = unsafe { ShowWindowAsync(h, SW_MAXIMIZE) };
        }
        let (w, down) = unsafe { (GetSystemMetrics(SM_CXSCREEN) as f32, GetSystemMetrics(SM_CYSCREEN) as f32) };
        genie.send(Ask::Only(id));
        genie.send(Ask::Dock(vec![(program_of(id).unwrap_or_default(), Rect::new(w * 0.5, down - 130.0, 84.0, 84.0))], down - 140.0, Default::default()));
        // Once there and back, so that it has the focus as after a click.
        pause(700);
        genie.send(Ask::Minimize(vec![id]));
        pause(1200);
        genie.send(Ask::Restore(vec![id]));
        pause(1500);
        order(h);
        let mut r = RECT::default();
        let _ = unsafe { windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32) };
        let k = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) } as f32 / 96.0;
        let (wide, high) = ((150.0 * k) as i32, (30.0 * k) as i32);
        let area = RECT { left: r.right - wide, top: r.top, right: r.right, bottom: r.top + high };
        let stop = Arc::new(AtomicBool::new(false));
        let camera = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                pictures(stop, false, area, |px| {
                    let any = |x0: f32, x1: f32, is: &dyn Fn([u8; 4]) -> bool| ((wide as f32 - x1 * k) as usize..(wide as f32 - x0 * k) as usize).any(|x| ((8.0 * k) as usize..(22.0 * k) as usize).any(|y| is(px(x, y))));
                    // Ours: the red one. Theirs: the line to minimize, far to the left of all of ours.
                    let ours = any(12.0, 20.0, &|p| p[2] > 235 && p[1].abs_diff(0x51) < 25 && p[0].abs_diff(0x58) < 25);
                    let title = px((wide as f32 - 85.0 * k) as usize, (14.0 * k) as usize);
                    let theirs = any(108.0, 122.0, &|p| (0..3).any(|c| p[c].abs_diff(title[c]) > 60));
                    (ours, theirs)
                })
            })
        };
        orchard::win::trace::take();
        let (start, mut rounds) = (Instant::now(), Vec::new());
        pause(150);
        for _ in 0..3 {
            let away = start.elapsed().as_secs_f32();
            if early {
                // As the yellow button does: first the pointer comes, then the button is held for a moment.
                genie.send(Ask::Hover(id));
                pause(250);
                genie.send(Ask::Pretend(true));
                genie.send(Ask::Ready(id, true));
                pause(90);
                genie.send(Ask::Pretend(false));
            }
            genie.send(Ask::Minimize(vec![id]));
            pause(1000);
            let back = start.elapsed().as_secs_f32();
            genie.send(Ask::Restore(vec![id]));
            pause(1300);
            rounds.push((away, back, start.elapsed().as_secs_f32()));
        }
        print!("{}", orchard::win::trace::summary(&orchard::win::trace::take()));
        stop.store(true, Relaxed);
        match camera.join().unwrap() {
            Err(e) => println!("nothing was filmed: {e}"),
            Ok(all) => {
                let line = |from: f32, to: f32| -> String { all.iter().filter(|a| a.0 >= from && a.0 < to).map(|(_, (ours, theirs))| if *theirs && !*ours { 'W' } else if *ours { 'o' } else { '-' }).collect() };
                for (away, back, end) in rounds {
                    println!("away {}\nback {}", line(away, back), line(back, end));
                }
            }
        }
    }

    /// How long the buttons need to go where the window is.
    pub fn delay() {
        let (_child, h) = open(false, 20);
        let _corners = Corners::start(None, Some(h.0 as isize));
        pause(900);
        let own = unsafe { GetWindow(h, GW_HWNDPREV) }.unwrap();
        let left = |h: HWND| { let mut r = RECT::default(); let _ = unsafe { GetWindowRect(h, &mut r) }; r.left };
        let right = left(own) - left(h);
        let (mut moved, mut followed) = (Vec::new(), Vec::new());
        for n in 0..600 {
            let x = 300 + (n % 100) * 7;
            let t = Instant::now();
            let _ = unsafe { SetWindowPos(h, None, x, 260, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            moved.push(t.elapsed().as_micros());
            while left(own) - x != right && t.elapsed().as_millis() < 100 {
                std::hint::spin_loop();
            }
            followed.push(t.elapsed().as_micros());
            pause(3);
        }
        for (what, mut all) in [("the window moves", moved), ("the buttons follow", followed)] {
            all.sort();
            println!("{what}: half within {} us, 9 of 10 within {}, 99 of 100 within {}", all[300], all[540], all[594]);
        }
    }

    pub fn lag(second: bool, every: u64) {
        let (_child, h) = open(false, 20);
        let id = h.0 as isize;
        let left = if second { unsafe { GetSystemMetrics(SM_CXSCREEN) + 120 } } else { 200 };
        let (top, reach) = (260, 1500);
        let to = |x: i32| drop(unsafe { SetWindowPos(HWND(id as *mut _), None, left + x, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) });
        to(0);
        let _corners = Corners::start(None, Some(id));
        pause(900);
        order(h);
        let stop = Arc::new(AtomicBool::new(false));
        let mut title = RECT::default();
        let _ = unsafe { GetClientRect(h, &mut title) };
        let mut corner = POINT::default();
        let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut corner) };
        let area = RECT { left, top: top + 2, right: left + reach + 500, bottom: corner.y + 10 };
        let camera = { let stop = stop.clone(); std::thread::spawn(move || film(stop, second, area)) };
        // Something has to change for there to be a picture at all.
        for n in 0..30 {
            to(n % 2);
            pause(16);
        }
        let start = Instant::now();
        while start.elapsed().as_secs_f32() < 5.0 {
            // To and fro in 1.7 seconds: at most 2700 pixels a second.
            let turn = start.elapsed().as_secs_f32() / 1.7 * std::f32::consts::TAU;
            to(((0.5 - turn.cos() * 0.5) * reach as f32) as i32);
            pause(every);
        }
        pause(200);
        stop.store(true, Relaxed);
        match camera.join().unwrap() {
            Err(e) => println!("nothing was filmed: {e}"),
            Ok(all) => {
                let off: Vec<(f32, i32)> = all.iter().filter_map(|(t, w, r)| Some((*t, (*r)? - (*w)?))).collect();
                let mut sorted: Vec<i32> = off.iter().map(|o| o.1).collect();
                sorted.sort();
                let Some(right) = sorted.get(sorted.len() / 2).copied() else { return println!("{} pictures, but no buttons on any", all.len()) };
                let mut far: Vec<i32> = off.iter().map(|o| (o.1 - right).abs()).collect();
                far.sort();
                // How long ago the window was where the buttons are.
                let speed = |i: usize| (all[i + 1].1? - all[i - 1].1?).checked_div(1).map(|d| d as f32 / (all[i + 1].0 - all[i - 1].0));
                let mut ages: Vec<f32> = (1..all.len() - 1).filter_map(|i| { let v = speed(i).filter(|v| v.abs() > 1200.0)?; Some(-((all[i].2? - all[i].1? - right) as f32) / v * 1000.0) }).collect();
                ages.sort_by(f32::total_cmp);
                if ages.len() > 20 {
                    println!("behind by ms, from the least to the most: {:?}", (0..=10).map(|n| (ages[(ages.len() - 1) * n / 10] * 10.0).round() / 10.0).collect::<Vec<_>>());
                }
                let late = far.iter().filter(|d| **d > 1).count();
                println!("{} pictures, buttons and window on {}; the first one is {right} pixels from the edge", all.len(), off.len());
                println!("not in their place on {late} pictures ({:.1} %), at most {} pixels, 99 of 100 within {}", late as f32 * 100.0 / far.len() as f32, far.last().unwrap(), far[far.len() * 99 / 100]);
            }
        }
    }
}
