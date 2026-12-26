use super::*;
use crate::gfx::bitmap::Bitmap;
use crate::ui::stage::ROOM;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

/// Windows of our own that nobody sees: they are hidden from the display, but not from Windows itself.
struct Windows {
    ids: Vec<isize>,
    thread: u32,
    work: Option<JoinHandle<()>>,
    /// Which windows are kept is known to all of the program: one test at a time.
    _alone: std::sync::MutexGuard<'static, ()>,
}

static ALONE: Mutex<()> = Mutex::new(());

/// The program of these windows is busy for so many milliseconds.
const BUSY: u32 = WM_APP + 1;

unsafe extern "system" fn plain(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_PAINT {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            let mut all = RECT::default();
            let _ = GetClientRect(h, &mut all);
            let b = CreateSolidBrush(COLORREF(GetWindowLongPtrW(h, GWLP_USERDATA) as u32));
            FillRect(dc, &all, b);
            let _ = DeleteObject(b.into());
            let _ = EndPaint(h, &p);
            return LRESULT(0);
        }
        if msg == BUSY {
            std::thread::sleep(Duration::from_millis(wp.0 as u64));
        }
        DefWindowProcW(h, msg, wp, lp)
    }
}

impl Windows {
    fn open(places: Vec<(RECT, u32)>) -> Windows {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let (tell, told) = channel();
        let work = std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = GetModuleHandleW(None).unwrap();
            let class = WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: w!("OrchardStageTest"), ..Default::default() };
            RegisterClassW(&class);
            let ids: Vec<isize> = places
                .iter()
                .map(|(r, colour)| {
                    let h = CreateWindowExW(WS_EX_NOACTIVATE, w!("OrchardStageTest"), w!("test"), WS_OVERLAPPEDWINDOW, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(instance.into()), None).unwrap();
                    let on = BOOL(1);
                    DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast(), 4).unwrap();
                    SetWindowLongPtrW(h, GWLP_USERDATA, *colour as isize);
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    h.0 as isize
                })
                .collect();
            tell.send((ids.clone(), GetCurrentThreadId())).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
            for id in ids {
                let _ = DestroyWindow(hwnd(id));
            }
        });
        let (ids, thread) = told.recv().unwrap();
        Windows { ids, thread, work: Some(work), _alone: alone }
    }

    fn keep_busy(&self, time: usize) {
        unsafe { PostMessageW(Some(hwnd(self.ids[0])), BUSY, WPARAM(time), LPARAM(0)) }.unwrap();
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = self.work.take().unwrap().join();
    }
}

fn set_up() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
    }
    window::register();
}

fn pump(k: &mut Keeper) {
    let mut m = MSG::default();
    while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&m) };
    }
    let wait = k.step();
    if wait > 0 {
        unsafe { MsgWaitForMultipleObjectsEx(None, wait.min(10), QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
}

/// Goes on until nothing moves any more.
fn run(k: &mut Keeper) {
    let began = Instant::now();
    loop {
        pump(k);
        let calm = k.sheets.iter().all(|s| matches!(s.real, Real::There | Real::Away) && !s.air) && !k.is_moving() && k.shooting.is_empty();
        if calm {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(6), "it never comes to rest: {:?}, {} photographs are missing\n{}", k.sheets.iter().map(|s| (s.real, s.air, s.motion.left_to_go(&s.goal, k.display.horizon()))).collect::<Vec<_>>(), k.shooting.len(), trace::summary(&trace::take()));
    }
}

fn is_near(a: RECT, b: RECT, by: i32) -> bool {
    [a.left - b.left, a.top - b.top, a.right - b.right, a.bottom - b.bottom].iter().all(|d| d.abs() <= by)
}

/// Clicks on the stack with this window.
fn click(k: &mut Keeper, id: isize) {
    let horizon = k.display.horizon();
    let q = k.stacks.iter().flat_map(|s| &s.sheets).find(|s| s.id == id).unwrap().pose.quad(horizon);
    let at = ((q.left + q.right) * 0.5, (q.near.0 + q.near.1) * 0.5);
    k.press = k.stack_at(at).map(|(g, id)| (g, id, at));
    assert!(k.press.is_some());
    k.click(at);
}

#[test]
fn windows_go_into_the_strip_and_come_back_to_their_places() {
    set_up();
    let d = Display::at((0, 0));
    let px = |x: f32, y: f32, w: f32, h: f32| d.pixels(Rect::new(x, y, w, h));
    let places = [px(300.0, 90.0, 420.0, 300.0), px(330.0, 120.0, 500.0, 320.0), px(360.0, 150.0, 460.0, 340.0), px(420.0, 100.0, 380.0, 280.0)];
    let own = Windows::open(places.iter().copied().zip([0x3030e0, 0x30b040, 0xe08020, 0x20b0f0]).collect());
    let [a, b, c, e] = own.ids[..] else { panic!() };
    let program = |id: isize| (id, if id == a { "a" } else if id == e { "e" } else { "b" }.to_string());
    let Ok(mut k) = Keeper::new((0, 0), Looks::default(), Some(Trial(own.ids.iter().map(|id| program(*id)).collect()))) else { return };
    let before: Vec<RECT> = own.ids.iter().map(|id| genie::frame_of(*id).unwrap()).collect();
    let iconic = || [a, b, c, e].map(is_iconic);
    run(&mut k);
    assert_eq!(iconic(), [false, true, true, true]);
    assert_eq!([a, b, c, e].map(keeps), [false, true, true, true], "they are not in the Dock");
    assert_eq!((k.place, k.stacks.len()), (Place::Ground, 2));
    assert!(k.sheets.iter().filter(|s| s.id != a).all(|s| s.small.is_some() && s.full.is_none()), "with a picture of each");
    assert_eq!(pick(&[a, b]), [a], "what is in the strip stays there");
    assert_eq!(pick(&[b, a]), [b, a], "no thread listens here: then others have to do it");

    click(&mut k, b);
    run(&mut k);
    assert_eq!(iconic(), [true, false, false, true]);
    assert_eq!([a, b, c, e].map(keeps), [true, false, false, true]);
    assert!((1..3).all(|i| is_near(genie::frame_of(own.ids[i]).unwrap(), before[i], 1)), "both are where they were");
    assert_eq!(k.stacks[0].sheets[0].id, a, "in the place of the other");

    // Another one, before that is over.
    click(&mut k, a);
    (0..6).for_each(|_| pump(&mut k));
    click(&mut k, e);
    run(&mut k);
    assert_eq!(iconic(), [true, true, true, false]);

    // One of two windows is dragged onto the stage.
    let q = k.stacks.iter().flat_map(|s| &s.sheets).find(|s| s.id == c).unwrap().pose.quad(k.display.horizon());
    k.lift(c, (q.left + 2.0, (q.near.0 + q.near.1) * 0.5));
    k.let_go((640.0, 420.0), false);
    run(&mut k);
    assert_eq!((iconic(), k.groups.stage()), ([true, true, false, false], &[c, e][..]));
    let there = genie::frame_of(c).unwrap();
    let r = d.points(there);
    assert!(r.contains(640.0, 420.0) && !is_near(there, before[2], 20) && (r.w - d.points(before[2]).w).abs() < 1.5, "under the pointer: {r:?}");

    // And back into the strip, to the other one of its program.
    k.take_out(c, before[2], (100.0, 300.0));
    (0..4).for_each(|_| {
        // The real pointer is somewhere else.
        k.advance_poses(0.007);
        let _ = k.draw_air();
        std::thread::sleep(Duration::from_millis(8));
        k.advance();
    });
    k.let_go((100.0, 300.0), false);
    run(&mut k);
    assert_eq!((iconic(), k.groups.stage()), ([true, true, true, false], &[e][..]));
    assert!(k.groups.strip().iter().any(|g| g.windows == [c, b]));

    // Somebody else brings one back.
    unsafe {
        let _ = ShowWindowAsync(hwnd(a), SW_SHOWNOACTIVATE);
    }
    std::thread::sleep(Duration::from_millis(120));
    k.wake(a);
    run(&mut k);
    assert_eq!((iconic(), keeps(a)), ([false, true, true, true], false));

    k.leave();
    let began = Instant::now();
    while !k.is_over() {
        pump(&mut k);
        assert!(began.elapsed() < Duration::from_secs(6));
    }
    assert_eq!((iconic(), [a, b, c, e].map(keeps)), ([false; 4], [false; 4]));
    for (id, was) in own.ids.iter().zip(&before) {
        assert!(is_near(genie::frame_of(*id).unwrap(), *was, 1), "every window is where it was");
    }
    let order: Vec<isize> = genie::in_order().map(|h| h.0 as isize).filter(|h| own.ids.contains(h)).collect();
    assert_eq!(order[0], a, "what was in front is in front");

    // The end comes at any time.
    k.stay();
    run(&mut k);
    assert_eq!(iconic(), [false, true, true, true]);
    k.end();
    assert_eq!((iconic(), keeps(b)), ([false; 4], false));
    // Windows says a moment later where they are.
    std::thread::sleep(Duration::from_millis(100));
    let after: Vec<RECT> = own.ids.iter().map(|id| genie::frame_of(*id).unwrap()).collect();
    assert!((0..4).all(|i| is_near(after[i], before[i], 1)), "{after:?} and not {before:?}");
}

/// Some windows, each of the program with its letter, the first of them on the stage and the others in the strip.
fn begun(places: &[(f32, f32, f32, f32)], programs: &str) -> Option<(Windows, Keeper)> {
    set_up();
    let d = Display::at((0, 0));
    let own = Windows::open(places.iter().map(|p| (d.pixels(Rect::new(p.0, p.1, p.2, p.3)), 0x30b040)).collect());
    let trial = own.ids.iter().copied().zip(programs.chars().map(String::from)).collect();
    // On a computer without a graphics card there is nothing to see.
    let k = Keeper::new((0, 0), Looks::default(), Some(Trial(trial))).ok()?;
    Some((own, k))
}

fn real(k: &Keeper, id: isize) -> Real {
    k.sheets.iter().find(|s| s.id == id).unwrap().real
}

/// Goes on until a window has been told to come back and has not done so yet: its program is busy just then.
fn until_told(own: &Windows, k: &mut Keeper, id: isize) {
    let began = Instant::now();
    let mut busy = false;
    while !matches!(real(k, id), Real::Returns(_, None)) {
        let (s, horizon) = (k.sheets.iter().find(|s| s.id == id).unwrap(), k.display.horizon());
        if !busy && s.real == Real::Away && s.air && s.motion.left_to_go(&s.goal, horizon) < 25.0 {
            busy = true;
            own.keep_busy(150);
        }
        pump(k);
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn a_window_that_comes_back_when_another_group_was_chosen_leaves_again() {
    let Some((own, mut k)) = begun(&[(300.0, 90.0, 420.0, 300.0), (330.0, 120.0, 500.0, 320.0)], "ab") else { return };
    let [a, b] = own.ids[..] else { panic!() };
    run(&mut k);
    click(&mut k, b);
    until_told(&own, &mut k, b);
    click(&mut k, a);
    run(&mut k);
    assert_eq!((k.groups.stage(), [a, b].map(is_iconic), [a, b].map(keeps)), (&[a][..], [false, true], [false, true]));
    k.end();
}

#[test]
fn a_maximized_window_stays_so_whoever_brings_it_back() {
    let Some((own, mut k)) = begun(&[(300.0, 90.0, 420.0, 300.0), (330.0, 120.0, 500.0, 320.0), (360.0, 150.0, 460.0, 340.0)], "abb") else { return };
    let [_, b, c] = own.ids[..] else { panic!() };
    let is_zoomed = || unsafe { IsZoomed(hwnd(c)) }.as_bool();
    unsafe {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        run(&mut k);
        GetWindowPlacement(hwnd(c), &mut p).unwrap();
        (p.flags, p.showCmd) = (WPF_RESTORETOMAXIMIZED, SW_SHOWMINNOACTIVE.0 as u32);
        SetWindowPlacement(hwnd(c), &p).unwrap();
        // Something else brings both of them back, as Win+Shift+M does.
        let _ = ShowWindowAsync(hwnd(b), SW_SHOWNOACTIVATE);
        let _ = ShowWindowAsync(hwnd(c), SW_SHOWNOACTIVATE);
    }
    std::thread::sleep(Duration::from_millis(120));
    assert!(is_zoomed());
    k.wake(b);
    run(&mut k);
    assert!(is_zoomed(), "asked once more it would get smaller");
    // And when everything ends while it is on its way.
    k.groups.clear();
    k.arrange();
    run(&mut k);
    assert!(is_iconic(c));
    k.groups.show(c);
    k.arrange();
    until_told(&own, &mut k, c);
    k.end();
    std::thread::sleep(Duration::from_millis(100));
    assert!(is_zoomed() && !is_iconic(b));
}

#[test]
fn a_program_that_was_only_busy_gets_its_window_back() {
    let Some((own, mut k)) = begun(&[(300.0, 90.0, 420.0, 300.0), (330.0, 120.0, 500.0, 320.0)], "ab") else { return };
    let [_, b] = own.ids[..] else { panic!() };
    let began = Instant::now();
    while !matches!(real(&k, b), Real::Leaves(_, Some(_))) {
        // Busy for longer than anybody waits, from just before it is told on.
        if k.sheets.iter().any(|s| s.id == b && s.covers) && k.late.is_empty() && began.elapsed() < Duration::from_secs(3) {
            own.keep_busy(1300);
            while k.sheets.iter().any(|s| s.id == b && !matches!(s.real, Real::Leaves(_, Some(_)))) {
                pump(&mut k);
            }
            break;
        }
        pump(&mut k);
    }
    // It is given up, and minimized after that.
    while began.elapsed() < Duration::from_secs(4) && (k.late.is_empty() || is_iconic(b)) {
        pump(&mut k);
    }
    assert_eq!(k.late.len(), 1, "nobody waits for it any more");
    while began.elapsed() < Duration::from_secs(5) && !k.late.is_empty() {
        pump(&mut k);
    }
    std::thread::sleep(Duration::from_millis(150));
    assert!(k.late.is_empty() && !is_iconic(b) && !keeps(b), "it is not in the Dock");
    k.end();
}

#[test]
fn after_a_change_of_the_displays_a_window_comes_back_where_windows_has_it() {
    let Some((own, mut k)) = begun(&[(300.0, 90.0, 420.0, 300.0), (330.0, 120.0, 500.0, 320.0)], "ab") else { return };
    let b = own.ids[1];
    run(&mut k);
    let before = genie::frame_once_restored(b).unwrap();
    // As if there had been another scale until now.
    k.display.k += 0.25;
    k.measure();
    // Windows moves what does not fit any more, when it gets round to it.
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe {
        GetWindowPlacement(hwnd(b), &mut p).unwrap();
        let r = p.rcNormalPosition;
        p.rcNormalPosition = RECT { left: r.left + 150, top: r.top + 60, right: r.right + 100, bottom: r.bottom + 60 };
        SetWindowPlacement(hwnd(b), &p).unwrap();
    }
    click(&mut k, b);
    run(&mut k);
    std::thread::sleep(Duration::from_millis(100));
    let after = genie::frame_of(b).unwrap();
    assert!(is_near(after, RECT { left: before.left + 150, top: before.top + 60, right: before.right + 100, bottom: before.bottom + 60 }, 2), "{after:?}");
    k.end();
}

#[test]
fn a_photograph_that_nobody_needs_does_not_stay() {
    let Some((own, mut k)) = begun(&[(300.0, 90.0, 420.0, 300.0)], "a") else { return };
    run(&mut k);
    // Briefly drag the test window. Verify an actual request and reply, even
    // on a desktop where Windows.Graphics.Capture cannot provide a frame.
    k.is_pulled(own.ids[0]);
    assert!(k.pull.is_some());
    let (id, shot) = k.shots.recv_timeout(Duration::from_secs(6)).expect("the camera must reply");
    assert_eq!(id, own.ids[0]);
    let unavailable = shot.is_err();
    k.develop(id, shot);
    assert!(k.shooting.is_empty());
    if unavailable {
        assert!(k.sheets[0].full.is_none(), "a failed request must not populate the cache");
        // The station name does not reveal whether the compositor can capture.
        // Feed the cache a small D3D texture only on an explicit capture error.
        let picture = warp::Painter::upload(&k.card.painter.device, 4, 4, &[[48, 176, 64, 255]; 16]).unwrap();
        k.keep_picture(id, picture);
    }
    assert!(k.sheets[0].full.is_some() && k.tidy_at.is_some_and(|t| t <= Instant::now() + LINGER));
    k.tidy_at = Some(Instant::now());
    pump(&mut k);
    assert!(k.sheets[0].full.is_none());
}

#[test]
fn points_and_pixels_of_a_display_agree() {
    let d = Display { id: 0, whole: RECT { left: -2560, top: 200, right: 0, bottom: 1640 }, room: RECT { left: -2560, top: 248, right: 0, bottom: 1540 }, k: 1.5 };
    let r = RECT { left: -2500, top: 300, right: -1000, bottom: 1200 };
    assert_eq!(d.pixels(d.points(r)), r);
    assert_eq!((d.points(d.whole).x, d.area().y, d.horizon()), (0.0, 32.0, 480.0));
    assert!(ROOM * d.k < 300.0);
}

/// What is on a surface now.
fn seen(k: &Keeper, s: &Surface) -> Bitmap {
    unsafe {
        let t: ID3D11Texture2D = s.chain.GetBuffer(0).unwrap();
        let mut d = D3D11_TEXTURE2D_DESC::default();
        t.GetDesc(&mut d);
        let copy = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, ..d };
        let mut c = None;
        k.card.painter.device.CreateTexture2D(&copy, None, Some(&mut c)).unwrap();
        let c = c.unwrap();
        k.card.painter.context.CopyResource(&c, &t);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        k.card.painter.context.Map(&c, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
        let px = (0..d.Height as usize).flat_map(|y| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize).cast::<[u8; 4]>(), d.Width as usize).to_vec()).collect();
        k.card.painter.context.Unmap(&c, 0);
        Bitmap::new(d.Width as usize, d.Height as usize, px)
    }
}

/// How long everything takes with windows of our own that nobody sees, and what is drawn meanwhile:
/// `cargo test --profile quick --lib -- --ignored --nocapture how_quickly_groups_change`
#[test]
#[ignore = "measures time and writes pictures"]
fn how_quickly_groups_change() {
    set_up();
    let d = Display::at((0, 0));
    let px = |x: f32, y: f32, w: f32, h: f32| d.pixels(Rect::new(x, y, w, h));
    let own = Windows::open(vec![(px(300.0, 60.0, 1100.0, 700.0), 0xf0f0f0), (px(340.0, 120.0, 1300.0, 800.0), 0x30b040), (px(500.0, 200.0, 900.0, 600.0), 0xe08020), (px(700.0, 100.0, 1000.0, 640.0), 0x20b0f0), (px(280.0, 90.0, 800.0, 560.0), 0x9040c0)]);
    let programs = ["a", "b", "b", "c", "d"];
    let mut k = Keeper::new((0, 0), Looks::default(), Some(Trial(own.ids.iter().copied().zip(programs.map(String::from)).collect()))).unwrap();
    let folder = std::path::Path::new("target/preview");
    std::fs::create_dir_all(folder).unwrap();
    let save = |b: &Bitmap, name: String| {
        let l = b.full();
        // On grey, as a file has no other way to show what is behind.
        let rgb: Vec<u8> = l.px.iter().flat_map(|p| [2, 1, 0].map(|i| (p[i] as u32 + 120 * (255 - p[3] as u32) / 255).min(255) as u8)).collect();
        image::RgbImage::from_raw(l.w as u32, l.h as u32, rgb).unwrap().save(folder.join(name)).unwrap();
    };
    trace::take();
    let t = Instant::now();
    run(&mut k);
    println!("switched on in {:?}", t.elapsed());
    print!("{}", trace::summary(&trace::take()));
    save(&seen(&k, &k.ground), "stage-ground.png".into());
    for (n, id) in [own.ids[1], own.ids[3], own.ids[0], own.ids[4]].into_iter().enumerate() {
        // The pointer has been there for a moment.
        k.hover = k.stacks.iter().find(|s| s.sheets.iter().any(|s| s.id == id)).map(|s| s.group);
        k.foresee();
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(300) {
            pump(&mut k);
        }
        trace::take();
        let t = Instant::now();
        click(&mut k, id);
        let mut first = None;
        let mut taken = 0;
        loop {
            pump(&mut k);
            assert!(t.elapsed() < Duration::from_secs(5));
            if k.is_air_shown {
                first.get_or_insert_with(|| t.elapsed());
                if n == 0 && taken < 40 && taken % 6 == 0 {
                    save(&seen(&k, &k.air), format!("stage-air-{taken:02}.png"));
                }
                taken += 1;
            }
            if k.sheets.iter().all(|s| matches!(s.real, Real::There | Real::Away) && !s.air) && !k.is_moving() {
                break;
            }
        }
        println!("a click: seen after {first:?}, over after {:?}, {taken} pictures", t.elapsed());
        print!("{}", trace::summary(&trace::take()));
    }
    k.end();
}

#[test]
fn a_maximized_window_fills_the_display_again_without_coming_to_the_front() {
    // Windows only promises that for the one that does come to the front.
    set_up();
    let own = Windows::open(vec![(RECT { left: 300, top: 200, right: 900, bottom: 700 }, 0)]);
    let h = hwnd(own.ids[0]);
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe {
        GetWindowPlacement(h, &mut p).unwrap();
        (p.flags, p.showCmd) = (WPF_RESTORETOMAXIMIZED, SW_SHOWMINNOACTIVE.0 as u32);
        SetWindowPlacement(h, &p).unwrap();
        assert!(IsIconic(h).as_bool());
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        assert!(!IsIconic(h).as_bool() && IsZoomed(h).as_bool());
    }
}
