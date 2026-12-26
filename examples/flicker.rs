//! Looks whether anything flickers when real windows go into the Dock and come back:
//! `cargo run --profile quick --example flicker -- [plain|whole|store|web|finder] [second]`
//!
//! It opens a window of that kind itself, puts a plain panel under it that covers everything else, and a small red
//! window of its own on top that stays there. Then it minimizes and restores the window it has opened, as a click on its
//! button and one on the Dock would, films that and tells for every picture of the display what changed that should not:
//! the red window must always be there, and the window must look as it did until it begins to move. Other people's
//! windows are never minimized, and no picture is kept while one of them is in front of the panel. With `hands` the user
//! clicks on the button instead, four times at most, and the window comes back by itself.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--own") => own::show(&args[1..]),
        _ => trial::run(&args),
    }
}

/// The panel, the red window and, if asked for, a plain window, in a process of their own.
#[cfg(windows)]
mod own {
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    pub const CLASS: PCWSTR = w!("OrchardTrial");
    pub const PANEL: PCWSTR = w!("Orchard: панель");
    pub const RED: PCWSTR = w!("Orchard: закреплённое окно");
    pub const PLAIN: PCWSTR = w!("Orchard: пробное окно");

    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            if msg != WM_PAINT {
                if msg == WM_DESTROY && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
                    PostQuitMessage(0);
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            let mut all = RECT::default();
            let _ = GetClientRect(h, &mut all);
            let fill = |r: RECT, rgb: u32| {
                let b = CreateSolidBrush(COLORREF(rgb));
                FillRect(dc, &r, b);
                let _ = DeleteObject(b.into());
            };
            let plain = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32).contains(WS_CAPTION);
            let red = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            fill(all, if plain { 0xf4f0f0 } else if red { 0x2020e0 } else { 0x907048 });
            for i in 0..if plain { all.bottom / 50 } else { 0 } {
                fill(RECT { left: 20, top: 20 + i * 50, right: 60, bottom: 54 + i * 50 }, [0x3030e0, 0x30b040, 0xe08020, 0x20b0f0][i as usize % 4]);
                fill(RECT { left: 80, top: 34 + i * 50, right: 80 + 37 * (i * 7 % 11 + 4), bottom: 42 + i * 50 }, 0x505050);
            }
            let _ = EndPaint(h, &p);
            LRESULT(0)
        }
    }

    /// `panel`, `red` and `plain` are left, top, right and bottom.
    pub fn show(args: &[String]) {
        let n: Vec<i32> = args.iter().filter_map(|a| a.parse().ok()).collect();
        let r = |i: usize| RECT { left: n[i], top: n[i + 1], right: n[i + 2], bottom: n[i + 3] };
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
            let tool = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            // The panel takes the focus when the window goes: else the one of somebody else would, and come to the front.
            for (title, r, ex, style) in [(PANEL, Some(r(0)), WINDOW_EX_STYLE(0), WS_POPUP), (RED, Some(r(4)), tool | WS_EX_TOPMOST, WS_POPUP), (PLAIN, (n.len() > 8).then(|| r(8)), WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW)] {
                let Some(r) = r else { continue };
                let h = CreateWindowExW(ex, CLASS, title, style, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(instance), None).unwrap();
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            // Never longer than this, whatever becomes of the one who started it.
            let end = SetTimer(None, 0, 60_000, None);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.message == WM_TIMER && m.hwnd.is_invalid() && m.wParam.0 == end {
                    break;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

#[cfg(windows)]
mod trial {
    use std::collections::HashSet;
    use std::process::{Child, Command};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use orchard::gfx::canvas::Rect;
    use orchard::ui::genie::Effect;
    use orchard::win::genie::{Ask, Genie};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute};
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{BOOL, Interface};

    use super::own;

    type Pixels = Vec<[u8; 4]>;

    fn pause(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn has<T: Default>(h: HWND, what: DWMWINDOWATTRIBUTE) -> T {
        let mut t = T::default();
        let _ = unsafe { DwmGetWindowAttribute(h, what, (&raw mut t).cast(), size_of::<T>() as u32) };
        t
    }

    fn process_of(h: HWND) -> u32 {
        let mut p = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        p
    }

    fn class_of(h: HWND) -> String {
        let mut b = [0u16; 128];
        let n = unsafe { GetClassNameW(h, &mut b) } as usize;
        String::from_utf16_lossy(&b[..n])
    }

    unsafe extern "system" fn collect(h: HWND, all: LPARAM) -> BOOL {
        // The list outlives the call that fills it.
        unsafe { (*(all.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }

    /// All windows that are seen, from the first one down.
    fn windows() -> Vec<HWND> {
        let mut all: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
        all.retain(|h| unsafe { IsWindowVisible(*h) }.as_bool() && has::<u32>(*h, DWMWA_CLOAKED) == 0);
        all
    }

    /// Whether anything but what belongs to the trial lies over a part of the screen. Overlays that let the mouse through
    /// belong there, and so does the Dock of an Orchard that runs: whether they stay is one of the questions.
    fn foreign(r: RECT, panel: HWND, mine: HWND) -> Option<HWND> {
        let all = windows();
        let Some(end) = all.iter().position(|h| *h == panel) else { return Some(panel) };
        all[..end].iter().copied().find(|&h| {
            let f = has::<RECT>(h, DWMWA_EXTENDED_FRAME_BOUNDS);
            let ex = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32);
            let over = f.left < r.right && r.left < f.right && f.top < r.bottom && r.top < f.bottom;
            over && !ex.contains(WS_EX_TRANSPARENT) && h != mine && class_of(h) != "OrchardLayer" && ![process_of(panel), process_of(mine), std::process::id()].contains(&process_of(h))
        })
    }

    struct Film {
        step: usize,
        size: (usize, usize),
        frames: Vec<(f32, Pixels)>,
        lost: usize,
    }

    fn film(stop: Arc<AtomicBool>, start: Instant, step: usize, screen: RECT, panel: isize, mine: isize) -> windows::core::Result<Film> {
        let (panel, mine) = (HWND(panel as *mut _), HWND(mine as *mut _));
        unsafe {
            let adapter = CreateDXGIFactory1::<IDXGIFactory1>()?.EnumAdapters1(0)?;
            let outputs = (0..).map_while(|i| adapter.EnumOutputs(i).ok()).filter_map(|o| Some((o.GetDesc().ok()?.DesktopCoordinates, o)));
            let (d, output) = outputs.into_iter().find(|(d, _)| d.left <= screen.left && screen.left < d.right && d.top <= screen.top && screen.top < d.bottom).ok_or(E_FAIL)?;
            let r = RECT { left: screen.left - d.left, top: screen.top - d.top, right: screen.right - d.left, bottom: screen.bottom - d.top };
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.ok_or(E_FAIL)?, context.ok_or(E_FAIL)?);
            let pictures = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
            let d = D3D11_TEXTURE2D_DESC { Width: w as u32, Height: h as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut copy = None;
            device.CreateTexture2D(&d, None, Some(&mut copy))?;
            let copy = copy.ok_or(E_FAIL)?;
            let size = (w / step, h / step);
            let (mut frames, mut lost) = (Vec::new(), 0);
            while !stop.load(Relaxed) && frames.len() * size.0 * size.1 < 400_000_000 {
                let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
                if pictures.AcquireNextFrame(50, &mut info, &mut picture).is_err() {
                    continue;
                }
                if info.LastPresentTime != 0
                    && let Some(p) = picture
                {
                    if foreign(screen, panel, mine).is_some() {
                        lost += 1;
                    } else {
                        let at = start.elapsed().as_secs_f32();
                        let from = D3D11_BOX { left: r.left as u32, top: r.top as u32, front: 0, right: r.right as u32, bottom: r.bottom as u32, back: 1 };
                        context.CopySubresourceRegion(&copy, 0, 0, 0, 0, &p.cast::<ID3D11Texture2D>()?, 0, Some(&from));
                        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                        context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                        let row = |y: usize| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * step * m.RowPitch as usize).cast::<[u8; 4]>(), w);
                        let px = (0..size.1).flat_map(|y| row(y).iter().step_by(step).take(size.0).copied()).collect();
                        context.Unmap(&copy, 0);
                        frames.push((at, px));
                    }
                }
                pictures.ReleaseFrame()?;
            }
            Ok(Film { step, size, frames, lost })
        }
    }

    fn far(a: &[u8; 4], b: &[u8; 4]) -> u8 {
        (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
    }

    impl Film {
        /// Compares every picture with one that is right, on a part of it: how many points differ clearly, by how much at
        /// most, and in which part.
        fn differs(&self, px: &Pixels, right: &Pixels, part: RECT) -> (usize, u8, RECT) {
            let (mut n, mut most, mut b) = (0, 0, RECT { left: i32::MAX, top: i32::MAX, right: 0, bottom: 0 });
            for y in part.top as usize / self.step..(part.bottom as usize / self.step).min(self.size.1) {
                for x in part.left as usize / self.step..(part.right as usize / self.step).min(self.size.0) {
                    let d = far(&px[y * self.size.0 + x], &right[y * self.size.0 + x]);
                    if d > 6 {
                        (n, most) = (n + 1, d.max(most));
                        let (x, y) = ((x * self.step) as i32, (y * self.step) as i32);
                        b = RECT { left: b.left.min(x), top: b.top.min(y), right: b.right.max(x), bottom: b.bottom.max(y) };
                    }
                }
            }
            (n, most, b)
        }

        /// How much lighter it is than it should be around the window, on the average, where its shadow lies.
        fn around(&self, px: &Pixels, right: &Pixels, window: RECT) -> f32 {
            let (mut sum, mut n) = (0i64, 0i64);
            let (l, t, r, b) = (window.left as usize, window.top as usize, window.right as usize, window.bottom as usize);
            for y in t / self.step..((b + 40) / self.step).min(self.size.1) {
                for x in l.saturating_sub(28) / self.step..((r + 28) / self.step).min(self.size.0) {
                    let (px_x, px_y) = (x * self.step, y * self.step);
                    let near = px_y > b + 4 && px_x > l + 40 && px_x < r - 40 || (px_x + 5 < l || px_x > r + 4) && px_y > t + 60 && px_y < b - 40;
                    if near {
                        let i = y * self.size.0 + x;
                        sum += px[i][1] as i64 - right[i][1] as i64;
                        n += 1;
                    }
                }
            }
            sum as f32 / n.max(1) as f32
        }

        fn save(&self, file: &str, from: f32, to: f32) {
            let chosen: Vec<&Pixels> = self.frames.iter().filter(|f| f.0 >= from && f.0 < to).map(|f| &f.1).take(30).collect();
            let ((w, h), columns) = (self.size, 6);
            let rows = chosen.len().div_ceil(columns);
            if rows > 0 {
                let mut rgb = vec![0u8; w * columns * h * rows * 3];
                for (n, px) in chosen.iter().enumerate() {
                    for (i, p) in px.iter().enumerate() {
                        let at = ((n / columns * h + i / w) * w * columns + n % columns * w + i % w) * 3;
                        rgb[at..at + 3].copy_from_slice(&[p[2], p[1], p[0]]);
                    }
                }
                std::fs::create_dir_all("target/preview").unwrap();
                image::save_buffer(file, &rgb, (w * columns) as u32, (h * rows) as u32, image::ColorType::Rgb8).unwrap();
                println!("  {file}");
            }
        }
    }

    /// Goes together with the trial, also when something fails.
    struct Helper(Child);

    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The window that was opened for the trial: it is asked to close at the end.
    struct Opened(HWND);

    impl Drop for Opened {
        fn drop(&mut self) {
            let _ = unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Opens something and waits for a window that was not there before.
    fn open(c: &mut Command, class: &str) -> Option<Opened> {
        let before: HashSet<isize> = windows().iter().map(|h| h.0 as isize).collect();
        c.spawn().ok()?;
        let new = (0..150).find_map(|_| {
            pause(60);
            windows().into_iter().find(|h| !before.contains(&(h.0 as isize)) && class_of(*h) == class && unsafe { GetWindowTextLengthW(*h) } > 0)
        })?;
        pause(1200);
        Some(Opened(new))
    }

    pub fn run(args: &[String]) {
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let kind = args.first().map_or("plain", |a| a.as_str());
        let Some(m) = display(args.iter().any(|a| a == "second")) else { return println!("there is no such display") };
        // The part that windows may have, without the menu bar and the Dock.
        let (work, whole) = (m.rcWork, kind == "whole");
        let panel = RECT { left: work.left, top: work.top, right: work.right, bottom: work.bottom - 4 };
        let window = RECT { left: work.left + 160, top: work.top + 90, right: work.left + 1460, bottom: work.top + 990 };
        let red = RECT { left: window.right - 420, top: window.top + 140, right: window.right - 120, bottom: window.top + 340 };
        let own = std::env::current_exe().unwrap();
        let mut c = Command::new(&own);
        c.arg("--own");
        let numbers = |r: RECT| [r.left, r.top, r.right, r.bottom].map(|v| v.to_string());
        c.args(numbers(panel)).args(numbers(red));
        if matches!(kind, "plain" | "whole") {
            c.args(numbers(window));
        }
        let _own = Helper(c.spawn().unwrap());
        let find = |title| (0..60).find_map(|_| { pause(30); unsafe { FindWindowW(own::CLASS, title) }.ok() });
        let (Some(panel_window), Some(red_window)) = (find(own::PANEL), find(own::RED)) else { return println!("no panel") };
        let scratch = std::env::temp_dir().join("orchard-trial");
        let _ = std::fs::create_dir_all(scratch.join("folder"));
        for n in 1..9 {
            let _ = std::fs::write(scratch.join("folder").join(format!("Файл {n}.txt")), "x");
        }
        let opened = match kind {
            "plain" | "whole" => find(own::PLAIN).map(Opened),
            "store" => open(&mut Command::new("calc.exe"), "ApplicationFrameWindow"),
            "web" => {
                let edge = ["C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "C:/Program Files/Microsoft/Edge/Application/msedge.exe"].into_iter().find(|p| std::path::Path::new(p).exists());
                // An empty profile of its own: the user's has nothing to do with this.
                edge.and_then(|e| open(Command::new(e).arg(format!("--user-data-dir={}", scratch.join("edge").display())).args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--new-window", "about:blank"]), "Chrome_WidgetWin_1"))
            }
            // Its settings are read from and written to a folder of this trial.
            "finder" => open(Command::new(own.parent().unwrap().parent().unwrap().join("orchard.exe")).arg("--finder").arg(scratch.join("folder")).env("APPDATA", &scratch), "OrchardFinder"),
            _ => return println!("no such kind"),
        };
        let Some(mine) = opened else { return println!("the window did not open") };
        let h = mine.0;
        unsafe {
            // Panel and window in front of everything ordinary, and no longer always on top.
            for w in [panel_window, h] {
                for z in [HWND_TOPMOST, HWND_NOTOPMOST] {
                    let _ = SetWindowPos(w, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
            if whole {
                let _ = ShowWindowAsync(h, SW_SHOWMAXIMIZED);
            } else if kind != "plain" {
                if IsZoomed(h).as_bool() {
                    let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
                    pause(500);
                }
                let _ = SetWindowPos(h, None, window.left, window.top, window.right - window.left, window.bottom - window.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        pause(500);
        let Some(g) = Genie::start(Effect::Genie, Vec::new()) else { return };
        let id = h.0 as isize;
        let icon = Rect::new((work.left + work.right) as f32 * 0.5 + 300.0, work.bottom as f32 - 80.0, 84.0, 84.0);
        g.send(Ask::Only(id));
        g.send(Ask::Dock(vec![(name_of(h), icon)], work.bottom as f32 - 90.0, Default::default()));
        // Once there and back, so that it has the focus as after a click.
        g.send(Ask::Minimize(vec![id]));
        pause(1300);
        g.send(Ask::Restore(vec![id]));
        pause(1500);
        let (frame, place) = (has::<RECT>(h, DWMWA_EXTENDED_FRAME_BOUNDS), || has::<RECT>(h, DWMWA_EXTENDED_FRAME_BOUNDS));
        println!("{kind}: {} at {frame:?}, in front: {}", class_of(h), unsafe { GetForegroundWindow() } == h);
        if let Some(o) = foreign(panel, panel_window, h) {
            // Never its title: only what is needed to know which one it is.
            println!("something else is in front: {} of {:?} at {:?}", class_of(o), orchard::win::genie::program_of(o.0 as isize).map(|p| p.rsplit('\\').next().unwrap_or("").to_string()), has::<RECT>(o, DWMWA_EXTENDED_FRAME_BOUNDS));
        }
        let (stop, start) = (Arc::new(AtomicBool::new(false)), Instant::now());
        let step = if whole { 6 } else { 4 };
        let camera = { let (stop, p, i) = (stop.clone(), panel_window.0 as isize, id); std::thread::spawn(move || film(stop, start, step, panel, p, i)) };
        pause(300);
        let now = || start.elapsed().as_secs_f32();
        let mut rounds = Vec::new();
        let by_hand = args.iter().any(|a| a == "hands");
        while by_hand && rounds.len() < 4 && now() < 75.0 {
            pause(2);
            if unsafe { IsIconic(h) }.as_bool() {
                let gone = now();
                pause(850);
                let back = now();
                g.send(Ask::Restore(vec![id]));
                pause(1300);
                rounds.push((rounds.len(), gone - 0.25, gone, gone, back, now()));
            }
        }
        for n in 0..if by_hand { 0 } else { 3 } {
            let hover = now();
            g.send(Ask::Hover(id));
            pause(260);
            let press = now();
            g.send(Ask::Press(id));
            pause(95);
            let release = now();
            // The program does it as soon as it hears that the button was let go.
            g.send(Ask::Release);
            let _ = unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) };
            pause(850);
            let back = now();
            g.send(Ask::Restore(vec![id]));
            pause(1250);
            rounds.push((n, hover, press, release, back, now()));
        }
        // Pressed, but let go somewhere else: nothing may happen at all.
        let mistake = now();
        if !by_hand {
            g.send(Ask::Press(id));
            pause(700);
        }
        stop.store(true, Relaxed);
        println!("in its place again: {}, still minimized: {}", place() == frame, unsafe { IsIconic(h) }.as_bool());
        match camera.join().unwrap() {
            Ok(f) => report(&f, &rounds, mistake, panel, frame, has::<RECT>(red_window, DWMWA_EXTENDED_FRAME_BOUNDS), kind),
            Err(e) => println!("nothing was filmed: {e}"),
        }
    }

    type Round = (usize, f32, f32, f32, f32, f32);

    fn report(f: &Film, rounds: &[Round], mistake: f32, panel: RECT, frame: RECT, red: RECT, kind: &str) {
        let on_panel = |r: RECT| RECT { left: (r.left - panel.left).max(0), top: (r.top - panel.top).max(0), right: r.right - panel.left, bottom: r.bottom - panel.top };
        let (window, red) = (on_panel(frame), on_panel(red));
        // Its thin line and its corners, and all the rest.
        let inner = RECT { left: window.left + 14, top: window.top + 14, right: window.right - 14, bottom: window.bottom - 14 };
        let show = |t: f32, px: &Pixels, right: &Pixels| {
            let ((d, most, b), (all, edge, _)) = (f.differs(px, right, inner), f.differs(px, right, window));
            let light = f.around(px, right, window);
            (d > 40 || all > d + 30 || light.abs() > 1.5).then(|| (d, format!("{t:.3}: inside {d} by {most} at {}..{} x {}..{}, edge {} by {edge}, shadow {light:+.1}", b.left.min(9999), b.right, b.top.min(9999), b.bottom, all - d)))
        };
        println!("{} pictures, {} left out because of other windows", f.frames.len(), f.lost);
        if f.frames.len() < 50 {
            return;
        }
        let red = RECT { left: red.left + 8, top: red.top + 8, right: red.right - 8, bottom: red.bottom - 8 };
        let gone = f.frames.iter().filter(|(_, px)| f.differs(px, &f.frames[0].1, red).0 > 20).count();
        println!("the red window is not whole in {gone} pictures");
        for &(n, hover, press, release, back, end) in rounds {
            let between = |a: f32, b: f32| f.frames.iter().filter(move |p| p.0 >= a && p.0 < b);
            let Some(right) = between(if n == 0 { 0.0 } else { hover - 1.0 }, hover).next_back().or(f.frames.first()) else { continue };
            println!("round {n}: the window against how it was before, seconds from letting go");
            let mut line: Vec<(usize, String)> = Vec::new();
            for (t, px) in between(hover, release + 0.12) {
                line.extend(show(t - release, px, &right.1));
            }
            line.iter().take(6).for_each(|l| println!("  in  {}", l.1));
            line.clear();
            let after = between(end - 0.3, end + 0.2).next_back().or(f.frames.last()).unwrap();
            for (t, px) in between(back + 0.40, end) {
                line.extend(show(t - back, px, &after.1));
            }
            // From when it is nearly in its place.
            let skip = line.iter().rposition(|l| l.0 > 1200).map_or(0, |i| i + 1);
            line.iter().skip(skip).take(8).for_each(|l| println!("  out {}", l.1));
            // Colours that come back slowly: how far off the middle of the window is, and when.
            let middle = |px: &Pixels| {
                let (x, y) = (window.right as usize * 3 / 4 / f.step, window.bottom as usize * 4 / 5 / f.step);
                px[y * f.size.0 + x]
            };
            let mut last = [0u8; 4];
            let mut track = String::new();
            for (t, px) in between(back + 0.40, end) {
                let c = middle(px);
                if far(&c, &last) > 0 {
                    track += &format!(" {:.3} {:?}", t - back, &c[..3]);
                    last = c;
                }
            }
            println!("  colour{track}");
            println!("  (pressed at {:.3})", press - release);
            if n == 1 {
                f.save(&format!("target/preview/flicker-{kind}-in.png"), release - 0.03, release + 0.2);
                f.save(&format!("target/preview/flicker-{kind}-out.png"), back + 0.46, back + 0.75);
            }
        }
        let right = f.frames.iter().rfind(|p| p.0 < mistake).unwrap_or(&f.frames[0]);
        let whole = RECT { left: 0, top: 0, right: panel.right - panel.left, bottom: panel.bottom - panel.top };
        for (t, px) in f.frames.iter().filter(|p| p.0 >= mistake) {
            let (d, most, b) = f.differs(px, &right.1, whole);
            if d > 200 {
                println!("  pressed and let go elsewhere, {:.3}: {d} by {most} at {}..{} x {}..{}", t - mistake, b.left, b.right, b.top, b.bottom);
            }
        }
    }

    fn display(second: bool) -> Option<MONITORINFO> {
        unsafe {
            let at = if second {
                let adapter = CreateDXGIFactory1::<IDXGIFactory1>().ok()?.EnumAdapters1(0).ok()?;
                (0..).map_while(|i| adapter.EnumOutputs(i).ok()).filter_map(|o| o.GetDesc().ok()).map(|d| d.DesktopCoordinates).find(|r| (r.left, r.top) != (0, 0)).map(|r| POINT { x: r.left + 10, y: r.top + 10 })?
            } else {
                POINT::default()
            };
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut m).as_bool().then_some(m)
        }
    }

    /// Under which name Orchard knows the program of a window.
    fn name_of(h: HWND) -> String {
        orchard::win::genie::program_of(h.0 as isize).unwrap_or_default()
    }
}
