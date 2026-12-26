//! Tries out `win/genie.rs` on the real screen, with windows of its own only:
//! `cargo run --profile quick --example genie -- [genie|scale] [hands]`
//!
//! It shows a plain panel in front of everything with a window on it, minimizes and restores that window a few times,
//! and closes both after some ten seconds. Meanwhile it films the panel, and nothing else, into
//! `target/preview/live-*.png` and prints where the upper edge of the window was in every picture of the display, and what
//! flickers. While another window is in front of the panel no picture is kept.
//! With `close` it films only the lower left corner of the window, but every pixel of it.
//! With `places` it is minimized before anybody looks and then fills the screen, both for a moment.
//! With `second` all of that is on another display than the main one.
//! With `hands` nothing is filmed: the window waits up to two minutes for its buttons to be clicked, says which, and
//! comes back. With `hands left` its title is mirrored, so that the buttons are at the left.
//! With `buttons` it only looks what Windows makes of a window whose title is told to be mirrored.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--windows") { probe::show() } else { trial::run(&args) }
}

#[cfg(windows)]
mod place {
    use windows::Win32::Foundation::RECT;
    use windows::core::{PCWSTR, w};

    pub const ASK: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
    pub const PROBE: PCWSTR = w!("OrchardProbe");
    pub const TITLE: PCWSTR = w!("Orchard: пробное окно");
    pub const PANEL: PCWSTR = w!("Orchard: панель");
    pub const STRIP: PCWSTR = w!("Orchard: полоска вместо Dock");

    /// The corner of the display to use, which the other process is told through this variable.
    pub const CORNER: &str = "ORCHARD_TRIAL_CORNER";

    /// What the window asks the user to do.
    pub const HINT: &str = "ORCHARD_TRIAL_HINT";

    /// The panel, the strip that stands for the Dock, and the window, in pixels.
    pub fn all() -> [RECT; 3] {
        let corner = std::env::var(CORNER).ok().and_then(|c| c.split_once(',').and_then(|c| Some((c.0.parse::<i32>().ok()?, c.1.parse::<i32>().ok()?)))).unwrap_or_default();
        let at = |x: i32, y: i32, w: i32, h: i32| RECT { left: corner.0 + x, top: corner.1 + y, right: corner.0 + x + w, bottom: corner.1 + y + h };
        [at(200, 160, 1500, 1200), at(500, 1230, 900, 110), at(260, 220, 1100, 760)]
    }

    /// The icon to which the window flies.
    pub fn icon() -> RECT {
        RECT { left: 1200, top: 1243, right: 1284, bottom: 1327 }
    }
}

/// The windows, in a process of their own: those of its own process are none of Orchard's business.
#[cfg(windows)]
mod probe {
    use super::place;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            let is_window = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32).contains(WS_CAPTION);
            match msg {
                WM_PAINT => {
                    let mut p = PAINTSTRUCT::default();
                    let dc = BeginPaint(h, &mut p);
                    let mut all = RECT::default();
                    let _ = GetClientRect(h, &mut all);
                    let fill = |r: RECT, rgb: u32| {
                        let b = CreateSolidBrush(COLORREF(rgb));
                        FillRect(dc, &r, b);
                        let _ = DeleteObject(b.into());
                    };
                    fill(all, if is_window { 0xf4f0f0 } else if all.bottom < 300 { 0x604030 } else { 0x907048 });
                    if is_window {
                        for i in 0..14 {
                            let y = 20 + i * 50;
                            fill(RECT { left: 20, top: y, right: 60, bottom: y + 34 }, [0x3030e0, 0x30b040, 0xe08020, 0x20b0f0][i as usize % 4]);
                            // The first rows say what to do, when there is something.
                            let hint = std::env::var(place::HINT).ok().and_then(|h| h.lines().nth(i as usize).map(str::to_string));
                            let text: Vec<u16> = hint.unwrap_or_else(|| format!("Строка {} пробного окна", i + 1)).encode_utf16().collect();
                            SetBkMode(dc, TRANSPARENT);
                            let _ = TextOutW(dc, 80, y + 8, &text);
                            fill(RECT { left: 20, top: y + 41, right: all.right - 20, bottom: y + 43 }, 0xb0a8a8);
                        }
                    }
                    let _ = EndPaint(h, &p);
                    LRESULT(0)
                }
                // What Windows makes of a point of the frame that it draws itself. Only the window's own process may ask.
                place::ASK => {
                    let mut answer = LRESULT(0);
                    if windows::Win32::Graphics::Dwm::DwmDefWindowProc(h, WM_NCHITTEST, WPARAM(0), lp, &mut answer).as_bool() { answer } else { LRESULT(-1) }
                }
                // Once the user has clicked here, the other process may bring the window to the front as the Dock does.
                WM_ACTIVATE => {
                    let _ = AllowSetForegroundWindow(u32::MAX);
                    DefWindowProcW(h, msg, wp, lp)
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(h, msg, wp, lp),
            }
        }
    }

    pub fn show() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: place::PROBE, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
            RegisterClassW(&class);
            let [panel, strip, window] = place::all();
            // Filmed, the panel has to stay in front of everything, so that nothing else is ever filmed. For the user's own
            // clicks nobody films, and the window is an ordinary one like most.
            let by_hand = std::env::var(place::HINT).is_ok();
            let top = if by_hand { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST };
            let plain = (top | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP);
            for (title, r, (ex, style)) in [(place::PANEL, panel, plain), (place::TITLE, window, (top, WS_OVERLAPPEDWINDOW)), (place::STRIP, strip, (plain.0 | WS_EX_TOPMOST, WS_POPUP))] {
                let h = CreateWindowExW(ex, place::PROBE, title, style, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(instance), None).unwrap();
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                if by_hand && title != place::STRIP {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
            // Never longer than this, whatever becomes of the one who started it.
            let end = SetTimer(None, 0, 200_000, None);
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use orchard::gfx::canvas::Rect;
    use orchard::ui::genie::Effect;
    use orchard::win::genie::{Ask, Genie};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_CLOAKED, DWMWA_NONCLIENT_RTL_LAYOUT, DwmGetWindowAttribute, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{Interface, PCWSTR, w};

    use super::place;

    /// Every so many pixels of the panel are kept in the film.
    const STEP: usize = 3;

    struct Film {
        step: usize,
        size: (usize, usize),
        /// When each picture came, in seconds, and what was on it.
        frames: Vec<(f32, Vec<[u8; 4]>)>,
    }

    /// Whether any window but ours lies over a part of the screen: then nothing of that is looked at.
    fn is_covered(r: RECT) -> bool {
        unsafe {
            let Ok(panel) = FindWindowW(place::PROBE, place::PANEL) else { return true };
            let (mut ours, mut next) = (0, GetTopWindow(None).ok());
            GetWindowThreadProcessId(panel, Some(&mut ours));
            for _ in 0..3000 {
                let Some(h) = next.filter(|h| !h.is_invalid()) else { return true };
                if h == panel {
                    return false;
                }
                let (mut whose, mut w, mut hidden) = (0, RECT::default(), 0u32);
                GetWindowThreadProcessId(h, Some(&mut whose));
                let _ = GetWindowRect(h, &mut w);
                let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut hidden).cast(), 4);
                let over = w.left < r.right && r.left < w.right && w.top < r.bottom && r.top < w.bottom;
                if over && hidden == 0 && IsWindowVisible(h).as_bool() && whose != ours && whose != std::process::id() {
                    return true;
                }
                next = GetWindow(h, GW_HWNDNEXT).ok();
            }
            true
        }
    }

    /// Films the panel until it is told to stop. Only what is on the panel is ever copied from the graphics card, and
    /// nothing at all while a window of somebody else is in front of it.
    fn film(stop: Arc<AtomicBool>, start: Instant, step: usize, r: RECT) -> windows::core::Result<Film> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let adapter = factory.EnumAdapters1(0)?;
            let outputs = (0..).map_while(|i| adapter.EnumOutputs(i).ok()).filter_map(|o| Some((o.GetDesc().ok()?.DesktopCoordinates, o)));
            let screen = r;
            let (d, output) = outputs.into_iter().find(|(d, _)| d.left <= r.left && r.left < d.right && d.top <= r.top && r.top < d.bottom).ok_or(E_FAIL)?;
            let r = RECT { left: r.left - d.left, top: r.top - d.top, right: r.right - d.left, bottom: r.bottom - d.top };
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
            let mut frames = Vec::new();
            while !stop.load(Relaxed) && frames.len() < 2200 {
                let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
                if pictures.AcquireNextFrame(50, &mut info, &mut picture).is_err() {
                    continue;
                }
                if info.LastPresentTime != 0
                    && !is_covered(screen)
                    && let Some(p) = picture
                {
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
                pictures.ReleaseFrame()?;
            }
            Ok(Film { step, size, frames })
        }
    }

    impl Film {
        /// The rows of the panel where the window begins and ends, in pixels of the panel.
        fn edges(&self, px: &[[u8; 4]]) -> Option<(usize, usize)> {
            let (w, _) = self.size;
            // The panel and the strip have one colour each.
            let plain = |p: &[u8; 4]| [[0x90, 0x70, 0x48], [0x60, 0x40, 0x30]].iter().any(|c| (0..3).all(|i| p[i].abs_diff(c[i]) < 14));
            let light = |p: &[u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32 > 520;
            let has = |row: &[[u8; 4]]| row.iter().filter(|p| !plain(p) && light(p)).count() > 4;
            let rows: Vec<usize> = px.chunks(w).enumerate().filter(|(_, r)| has(r)).map(|(y, _)| y * self.step).collect();
            Some((*rows.first()?, *rows.last()?))
        }

        fn tell(&self, name: &str, from: f32) {
            println!("\n{name}: seconds since it was asked for, upper and lower edge of the window on the panel");
            let line: Vec<String> = self.frames.iter().filter(|f| f.0 >= from - 0.03).map(|(t, px)| format!("{:.3} {}", t - from, self.edges(px).map_or("-".into(), |e| format!("{}..{}", e.0, e.1)))).collect();
            line.chunks(9).for_each(|c| println!("  {}", c.join("   ")));
        }

        /// How light some places are in every picture in which one of them changes: the shadow below the window and beside
        /// it, its title, its middle and its corner.
        fn places(&self, from: f32) {
            let mean = |px: &[[u8; 4]], x: usize, y: usize, w: usize, h: usize| {
                let (x, y, w, h) = (x / self.step, y / self.step, (w / self.step).max(1), (h / self.step).max(1));
                let sum: u32 = (y..y + h).flat_map(|j| px[j * self.size.0 + x..j * self.size.0 + x + w].iter().map(|p| (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3)).sum();
                sum as f32 / (w * h) as f32
            };
            let mut last = [0.0f32; 5];
            for (t, px) in &self.frames {
                let now = [mean(px, 600, 821, 60, 6), mean(px, 52, 400, 9, 60), mean(px, 100, 72, 240, 24), mean(px, 700, 420, 30, 6), mean(px, 69, 60, 3, 3)];
                if now.iter().zip(&last).any(|(a, b)| (a - b).abs() > 0.7) {
                    println!("  {:.3}: below {:.0}, beside {:.0}, title {:.0}, middle {:.0}, corner {:.0}", t - from, now[0], now[1], now[2], now[3], now[4]);
                }
                last = now;
            }
        }

        /// Finds what flickers: points that change and are what they were again within a few pictures. Returns the
        /// numbers of the worst pictures.
        fn flicker(&self, from: f32) -> Vec<usize> {
            let far = |a: &[u8; 4], b: &[u8; 4]| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
            let mut worst = Vec::new();
            for i in 1..self.frames.len().saturating_sub(1) {
                let (before, now) = (&self.frames[i - 1].1, &self.frames[i].1);
                let (mut changed, mut back, mut most) = (0, 0, 0);
                let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0, 0);
                for (n, (a, b)) in before.iter().zip(now).enumerate() {
                    let d = far(a, b);
                    if d > 5 {
                        changed += 1;
                        if self.frames[i + 1..].iter().take(4).any(|f| far(a, &f.1[n]) < d / 3) {
                            (back, most) = (back + 1, d.max(most));
                            let (x, y) = (n % self.size.0 * self.step, n / self.size.0 * self.step);
                            (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
                        }
                    }
                }
                if back > 400 {
                    println!("  {:.3}: {back} of {changed} changed points come back, by up to {most}, within {left}..{right} x {top}..{bottom}", self.frames[i].0 - from);
                    worst.push(i);
                }
            }
            worst
        }

        /// Puts pictures side by side: the first ones without a gap, then every so many.
        fn save(&self, name: &str, from: f32) {
            let all: Vec<_> = self.frames.iter().filter(|f| f.0 >= from - 0.01).collect();
            // Of the corner every single one.
            let every = if self.step == 1 { 1 } else { (all.len() / 24).max(1) };
            let chosen: Vec<_> = all.iter().take(12).chain(all.iter().skip(12).step_by(every)).take(if self.step == 1 { 110 } else { 36 }).collect();
            let ((w, h), columns) = (self.size, if self.step == 1 { 10 } else { 6 });
            let rows = chosen.len().div_ceil(columns);
            if rows == 0 {
                return println!("{name}: nothing was filmed");
            }
            let mut rgb = vec![0u8; w * columns * h * rows * 3];
            for (n, (_, px)) in chosen.iter().enumerate() {
                for (i, p) in px.iter().enumerate() {
                    let at = ((n / columns * h + i / w) * w * columns + n % columns * w + i % w) * 3;
                    rgb[at..at + 3].copy_from_slice(&[p[2], p[1], p[0]]);
                }
            }
            let file = format!("target/preview/live-{name}.png");
            std::fs::create_dir_all("target/preview").unwrap();
            image::save_buffer(&file, &rgb, (w * columns) as u32, (h * rows) as u32, image::ColorType::Rgb8).unwrap();
            println!("{file}");
        }
    }

    fn find(title: PCWSTR) -> Option<HWND> {
        (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(30));
            unsafe { FindWindowW(place::PROBE, title) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
        })
    }

    fn pause(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    /// The corner of a display that is not the main one.
    fn second() -> Option<(i32, i32)> {
        unsafe {
            let adapter = CreateDXGIFactory1::<IDXGIFactory1>().ok()?.EnumAdapters1(0).ok()?;
            let all = (0..).map_while(|i| adapter.EnumOutputs(i).ok()).filter_map(|o| o.GetDesc().ok());
            all.map(|d| (d.DesktopCoordinates.left, d.DesktopCoordinates.top)).find(|c| *c != (0, 0))
        }
    }

    /// The other process, which goes together with this one, also when something fails.
    struct Windows(std::process::Child);

    impl Drop for Windows {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    pub fn run(args: &[String]) {
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let effect = if args.iter().any(|a| a == "scale") { Effect::Scale } else { Effect::Genie };
        let own = std::env::current_exe().unwrap();
        if args.iter().any(|a| a == "second") {
            let Some((x, y)) = second() else { return println!("there is only one display") };
            // Nothing else runs yet that could read it.
            unsafe { std::env::set_var(place::CORNER, format!("{x},{y}")) };
        }
        if args.iter().any(|a| a == "hands") {
            let left = args.iter().any(|a| a == "left");
            let hint = if left { "Кнопки слева. Нажмите черту 2 раза,\nпотом квадрат 2 раза,\nпотом крестик." } else { "Нажмите черту справа вверху 3 раза.\nОкно вернётся само через секунду.\nПотом закройте его крестиком." };
            unsafe { std::env::set_var(place::HINT, hint) };
        }
        let _windows = Windows(std::process::Command::new(&own).arg("--windows").spawn().unwrap());
        if let (Some(window), Some(strip)) = (find(place::TITLE), find(place::STRIP)) {
            let id = window.0 as isize;
            if args.iter().any(|a| a == "buttons") {
                mirrored(window);
                return;
            }
            let odd = args.iter().any(|a| a == "places");
            if odd {
                let _ = unsafe { ShowWindowAsync(window, SW_SHOWMINNOACTIVE) };
                pause(600);
            }
            match Genie::start(effect, vec![strip.0 as isize]) {
                Some(g) => {
                    let i = place::icon();
                    let icon = Rect::new(i.left as f32, i.top as f32, (i.right - i.left) as f32, (i.bottom - i.top) as f32);
                    g.send(Ask::Only(id));
                    g.send(Ask::Dock(vec![(own.to_string_lossy().to_lowercase(), icon)], place::all()[1].top as f32, Default::default()));
                    pause(500);
                    if args.iter().any(|a| a == "hands") {
                        by_hand(&g, window, args.iter().any(|a| a == "left"))
                    } else if odd {
                        in_odd_places(&g, window)
                    } else { by_itself(&g, window, args.iter().any(|a| a == "close")) }
                }
                None => println!("no graphics card can do this"),
            }
        }
    }

    /// Asks for a mirrored title, from another process as Orchard would, and says where the buttons are then.
    fn mirrored(window: HWND) {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(window, &mut r) };
        for on in [false, true] {
            let value = windows::core::BOOL::from(on);
            let set = unsafe { DwmSetWindowAttribute(window, DWMWA_NONCLIENT_RTL_LAYOUT, (&raw const value).cast(), 4) };
            // The frame is worked out anew: perhaps the buttons react where they are drawn then.
            let _ = unsafe { SetWindowPos(window, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            let stop = Arc::new(AtomicBool::new(false));
            let other = stop.clone();
            let camera = std::thread::spawn(move || film(other, Instant::now(), 1, place::all()[0]));
            pause(600);
            stop.store(true, Relaxed);
            // What the window says about the points along its title, as one letter for every 12 pixels.
            let row = |ask: u32, y: i32| -> String {
                (r.left..r.right)
                    .step_by(12)
                    .map(|x| {
                        let mut answer = 0;
                        unsafe { SendMessageTimeoutW(window, ask, WPARAM(0), LPARAM(((y as isize) << 16) | x as isize), SMTO_ABORTIFHUNG, 200, Some(&mut answer)) };
                        match answer as u32 {
                            u32::MAX => '-',
                            HTMINBUTTON => '_',
                            HTMAXBUTTON => 'O',
                            HTCLOSE => 'X',
                            HTCAPTION => '.',
                            HTSYSMENU => 's',
                            HTCLIENT => 'c',
                            _ => '?',
                        }
                    })
                    .collect()
            };
            let mut b = RECT::default();
            let _ = unsafe { DwmGetWindowAttribute(window, DWMWA_CAPTION_BUTTON_BOUNDS, (&raw mut b).cast(), size_of::<RECT>() as u32) };
            println!("mirrored {on}: {set:?}, buttons at {}..{} of {}, down to {}", b.left, b.right, r.right - r.left, b.bottom);
            println!("  the window says  {}\n  Windows says     {}", row(WM_NCHITTEST, r.top + 24), row(place::ASK, r.top + 24));
            if let Ok(film) = camera.join().unwrap()
                && let Some((_, px)) = film.frames.last()
            {
                let rgb: Vec<u8> = px.iter().take(film.size.0 * 160).flat_map(|p| [p[2], p[1], p[0]]).collect();
                let file = format!("target/preview/live-buttons-{on}.png");
                image::save_buffer(&file, &rgb, film.size.0 as u32, 160, image::ColorType::Rgb8).unwrap();
                println!("{file}");
            }
        }
    }

    /// The window comes back by itself a second after it was put away.
    fn by_hand(g: &Genie, window: HWND, left: bool) {
        println!("click the button with the line on the window; it comes back by itself");
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        if left {
            let on = windows::core::BOOL(1);
            let _ = unsafe { DwmSetWindowAttribute(window, DWMWA_NONCLIENT_RTL_LAYOUT, (&raw const on).cast(), 4) };
        }
        let (start, mut held) = (Instant::now(), false);
        // Two minutes for the first click, and then a quarter of one after each.
        let mut until = start + Duration::from_secs(120);
        while Instant::now() < until {
            pause(5);
            // Every press on the window, and what the window says is there. Presses elsewhere are nobody's business.
            let now = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
            if now && !held {
                let (mut p, mut r, mut answer) = (POINT::default(), RECT::default(), 0usize);
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    let _ = GetWindowRect(window, &mut r);
                    if p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom {
                        SendMessageTimeoutW(window, WM_NCHITTEST, WPARAM(0), LPARAM(((p.y as isize) << 16) | p.x as isize), SMTO_ABORTIFHUNG, 100, Some(&mut answer));
                        until = Instant::now() + Duration::from_secs(15);
                        println!("{:.1} s: pressed {} of {} and {} down, answer {answer}, fills the screen: {}", start.elapsed().as_secs_f32(), p.x - r.left, r.right - r.left, p.y - r.top, IsZoomed(window).as_bool());
                    }
                }
            }
            held = now;
            if !unsafe { IsWindow(Some(window)) }.as_bool() {
                return println!("{:.1} s: closed", start.elapsed().as_secs_f32());
            }
            if unsafe { IsIconic(window) }.as_bool() {
                pause(40);
                let flies = unsafe { FindWindowW(w!("OrchardGenie"), w!("Orchard Genie")) }.is_ok();
                println!("{:.1} s: minimized, {}", start.elapsed().as_secs_f32(), if flies { "it flies" } else { "Windows does it" });
                pause(1100);
                g.send(Ask::Restore(vec![window.0 as isize]));
                pause(900);
            }
        }
    }

    fn in_odd_places(g: &Genie, window: HWND) {
        let id = window.0 as isize;
        let (stop, start) = (Arc::new(AtomicBool::new(false)), Instant::now());
        let other = stop.clone();
        let camera = std::thread::spawn(move || film(other, start, STEP, place::all()[0]));
        pause(300);
        let mut marks = Vec::new();
        for (name, a) in [("unknown", Ask::Restore(vec![id])), ("whole-in", Ask::Minimize(vec![id])), ("whole-out", Ask::Restore(vec![id]))] {
            if name == "whole-in" {
                let _ = unsafe { ShowWindowAsync(window, SW_SHOWMAXIMIZED) };
                pause(500);
            }
            marks.push((name, start.elapsed().as_secs_f32()));
            g.send(a);
            pause(1000);
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(window, &mut r) };
            println!("{name}: the window is at {r:?}, it fills the screen: {}", unsafe { IsZoomed(window) }.as_bool());
        }
        stop.store(true, Relaxed);
        if let Ok(film) = camera.join().unwrap() {
            for (name, from) in marks {
                let part = Film { step: STEP, size: film.size, frames: film.frames.iter().filter(|f| f.0 >= from - 0.02 && f.0 < from + 0.95).cloned().collect() };
                part.save(name, from);
            }
        }
    }

    fn by_itself(g: &Genie, window: HWND, close: bool) {
        let id = window.0 as isize;
        let (stop, start) = (Arc::new(AtomicBool::new(false)), Instant::now());
        let other = stop.clone();
        let [panel, _, w] = place::all();
        let (step, area) = if close { (1, RECT { left: w.left - 40, top: w.bottom - 110, right: w.left + 200, bottom: w.bottom + 70 }) } else { (STEP, panel) };
        let camera = std::thread::spawn(move || film(other, start, step, area));
        pause(400);
        let place = || {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(window, &mut r) };
            r
        };
        let (before, mut marks) = (place(), Vec::new());
        let mut act = |name: &'static str, wait: u64, f: &dyn Fn()| {
            marks.push((name, start.elapsed().as_secs_f32()));
            f();
            pause(wait);
        };
        act("in-asked", 1100, &|| assert!(g.send(Ask::Minimize(vec![id]))));
        act("out", 1300, &|| assert!(g.send(Ask::Restore(vec![id]))));
        // As the program itself does it when its button is let go: after an ordinary click, and after a tap on a touchpad.
        let away = || assert!(unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) }.is_ok());
        for (name, back, held) in [("in-click", "out-click", 100), ("in-tap", "out-tap", 8)] {
            act(name, 1000, &|| {
                g.send(Ask::Press(id));
                pause(held);
                g.send(Ask::Release);
                away();
            });
            act(back, 1100, &|| assert!(g.send(Ask::Restore(vec![id]))));
        }
        // As with keys: nobody knows of it before, and Windows does it in its own way.
        act("in-sudden", 700, &away);
        act("out-again", 1100, &|| assert!(g.send(Ask::Restore(vec![id]))));
        act("turns", 1500, &|| {
            for a in [Ask::Minimize(vec![id]), Ask::Restore(vec![id]), Ask::Minimize(vec![id]), Ask::Restore(vec![id])] {
                g.send(a);
                pause(250);
            }
        });
        stop.store(true, Relaxed);
        println!("the window is {}", if place() == before { "where it was" } else { "somewhere else" });
        match camera.join().unwrap() {
            Ok(film) => {
                for (i, (name, from)) in marks.iter().enumerate() {
                    let to = marks.get(i + 1).map_or(f32::MAX, |m| m.1);
                    let part = Film { step, size: film.size, frames: film.frames.iter().filter(|f| f.0 >= from - 0.05 && f.0 < to - 0.05).cloned().collect() };
                    part.tell(name, *from);
                    println!("{name}: what flickers");
                    part.flicker(*from);
                    if !close {
                        println!("{name}: some places");
                        part.places(*from);
                    }
                    part.save(name, *from);
                }
            }
            Err(e) => println!("the panel could not be filmed: {e}"),
        }
    }
}
