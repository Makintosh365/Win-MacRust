use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_QUIET_TIME, SHQueryUserNotificationState};

use super::*;

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}

#[test]
fn places_survive_the_way_through_a_message() {
    for p in [r(0, 0, 1915, 2160), r(-2560, -1440, -1285, 0), r(100_000, -100_000, 100_001, -5)] {
        let (a, b) = pack(p);
        assert_eq!(unpack(a, b), p);
    }
}

#[test]
fn where_windows_were_survives_the_way_through_a_file() {
    let a = Home { rect: r(-100, 39, 1200, 900), zoomed: false };
    let b = Home { rect: r(5, 6, 700, 800), zoomed: true };
    // No window has this number, so no process either.
    let text = a.line(17) + "nonsense\n1\t2\t3\n9\t9\t50\t50\t40\t60\t0\n" + &b.line(18);
    assert_eq!(read(&text), [(17, 0, a), (18, 0, b)]);
    assert!(read("").is_empty());
}

#[test]
fn nobody_is_sent_back_to_a_display_that_is_gone() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // It is never shown.
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!("Orchard Trial"), WS_OVERLAPPEDWINDOW, 300, 200, 640, 480, None, None, None, None).unwrap();
        let id = h.0 as isize;
        Home { rect: r(29_000, 400, 29_800, 1000), zoomed: false }.give(id);
        let there = whole_of(id).unwrap();
        assert!(!MonitorFromRect(&there, MONITOR_DEFAULTTONULL).is_invalid(), "{there:?}");
        assert_eq!(((there.right - there.left), (there.bottom - there.top)), (800, 600));
        // One that its program has hidden is not shown by that.
        Home { rect: r(320, 240, 900, 700), zoomed: true }.give(id);
        assert!(whole_of(id) == Some(r(320, 240, 900, 700)) && !IsWindowVisible(h).as_bool());
        let _ = DestroyWindow(h);
    }
}

// ---- with real windows

struct Trial {
    keeper: Keeper,
    windows: Vec<isize>,
    view: View,
    folder: PathBuf,
    pictures: Vec<(String, Vec<[u8; 4]>)>,
}

/// A window that draws a frame and some lines, like that of a program, and does not get narrower than `LEAST_WIDTH`.
unsafe extern "system" fn program(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_GETMINMAXINFO => {
                // Also when it is maximized it only covers a small part of the display.
                let m = &mut *(lp.0 as *mut MINMAXINFO);
                (m.ptMinTrackSize, m.ptMaxSize) = (POINT { x: LEAST_WIDTH, y: 120 }, POINT { x: 700, y: 500 });
                let main = View::main().area;
                m.ptMaxPosition = POINT { x: main.right - 1100, y: main.bottom - 800 };
                return LRESULT(0);
            }
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                let mut c = RECT::default();
                let _ = GetClientRect(h, &mut c);
                let n = GetWindowLongPtrW(h, GWLP_USERDATA) as u32;
                let brush = CreateSolidBrush(COLORREF([0xf0e0d0, 0xd0f0e0, 0xe0d0f0, 0xd8d8d8][n as usize % 4]));
                FillRect(dc, &c, brush);
                let _ = DeleteObject(brush.into());
                let dark = CreateSolidBrush(COLORREF(0x604020));
                for y in (20..c.bottom - 20).step_by(24) {
                    FillRect(dc, &r(20, y, c.right - 20, y + 6), dark);
                }
                let _ = DeleteObject(dark.into());
                let _ = EndPaint(h, &p);
                return LRESULT(0);
            }
            WM_SIZE => {
                let _ = InvalidateRect(Some(h), None, false);
            }
            _ => {}
        }
        DefWindowProcW(h, msg, wp, lp)
    }
}

const LEAST_WIDTH: i32 = 300;

impl Trial {
    fn new(name: &str) -> Trial {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        // Nothing is put over a game or a film.
        let state = unsafe { SHQueryUserNotificationState() };
        assert!(state.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS || s == QUNS_QUIET_TIME), "something fills the display: try again later");
        window::register();
        register();
        let main = View::main();
        // A part of the main display that is out of the way, and as small as can be.
        let (x, y) = (main.area.right - 1240, main.area.bottom - 900);
        let view = View { area: r(x, y, x + 1200, y + 750), k: 1.0 };
        let mut windows = Vec::new();
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(program), hInstance: instance.into(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap(), lpszClassName: w!("OrchardTrial"), ..Default::default() });
            for (i, (l, t, w, h)) in [(60, 60, 640, 420), (420, 120, 520, 560), (120, 260, 700, 380)].into_iter().enumerate() {
                // A tool window is in no list of programs: whatever runs on this computer takes no notice of it.
                let hw = CreateWindowExW(WS_EX_TOOLWINDOW, w!("OrchardTrial"), w!("Orchard Trial"), WS_OVERLAPPEDWINDOW, x + l, y + t, w, h, None, None, Some(instance.into()), None).unwrap();
                SetWindowLongPtrW(hw, GWLP_USERDATA, i as isize);
                let _ = ShowWindow(hw, SW_SHOWNA);
                windows.push(hw.0 as isize);
            }
        }
        // The last one lies on top.
        windows.reverse();
        let folder = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut keeper = Keeper::new(HWND_TOPMOST, None, folder.join("split.txt"));
        keeper.trial = Some((view, windows.clone()));
        Trial { keeper, windows, view, folder, pictures: Vec::new() }
    }

    /// Runs for a while as the thread would, or until something is so.
    fn run(&mut self, time: f32, mut until: impl FnMut(&Keeper) -> bool) -> f32 {
        let (start, mut last) = (Instant::now(), Instant::now());
        while start.elapsed().as_secs_f32() < time && !until(&self.keeper) {
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            for (event, id) in HEARD.take() {
                self.keeper.on(event, id);
            }
            for (id, what) in TOLD.take() {
                self.keeper.told(id, what);
            }
            window::take_events();
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            last = Instant::now();
            self.keeper.step(dt);
            std::thread::sleep(Duration::from_millis(5));
        }
        start.elapsed().as_secs_f32()
    }

    fn picture(&mut self, name: &str) {
        let (a, (w, h)) = (self.view.area, self.view.size());
        let _ = unsafe { DwmFlush() };
        self.pictures.push((name.into(), window::capture(a.left, a.top, w, h)));
    }

    /// Where a window is seen, from the corner of the part of the desktop.
    fn at(&self, i: usize) -> RECT {
        let f = frame_of(self.windows[i]).unwrap();
        shifted(f, (-self.view.area.left, -self.view.area.top))
    }

    fn two(&self) -> &Two {
        &self.keeper.pairs[0]
    }

    fn half(&self, side: Side) -> RECT {
        around(self.two().cut.half(side), [0; 4])
    }

    /// From the highest to the lowest, by their number here; 10 is the bar and 11 the ground.
    fn order(&self) -> Vec<usize> {
        let mut all = Vec::new();
        let mut next = unsafe { GetTopWindow(None) };
        while let Ok(h) = next {
            let id = if unsafe { IsWindowVisible(h) }.as_bool() { h.0 as isize } else { 0 };
            let two = self.keeper.pairs.first();
            let known = self.windows.iter().position(|w| *w == id && id != 0).or(two.filter(|t| t.bar.id() == id).map(|_| 10)).or(two.filter(|t| t.ground.id() == id).map(|_| 11));
            all.extend(known);
            next = unsafe { GetWindow(h, GW_HWNDNEXT) };
        }
        all
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.keeper.end();
        for w in &self.windows {
            let _ = unsafe { DestroyWindow(hwnd(*w)) };
        }
        let _ = std::fs::remove_dir_all(&self.folder);
        if let Some(to) = std::env::var_os("ORCHARD_PICTURES") {
            for (name, px) in &self.pictures {
                let rgb: Vec<u8> = px.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
                let (w, h) = self.view.size();
                let _ = image::save_buffer(Path::new(&to).join(format!("split-{name}.png")), &rgb, w as u32, h as u32, image::ColorType::Rgb8);
            }
        }
    }
}

/// The whole way with three windows of its own on a small part of the desktop, 1200 by 750 pixels at the lower right, for
/// about eight seconds. With `ORCHARD_PICTURES=folder` it leaves pictures of every step there.
/// `cargo test --profile quick --lib -- --ignored --nocapture two_windows_share`
#[test]
#[ignore = "opens windows of its own for some seconds"]
fn two_windows_share_a_part_of_the_desktop() {
    let mut t = Trial::new("split");
    let homes: Vec<RECT> = (0..3).map(|i| t.at(i)).collect();
    t.run(0.3, |_| false);
    t.picture("0-before");
    // The first one, which lies on top, goes to the left.
    let first = t.windows[0];
    t.keeper.begin(first, Side::Left);
    assert!(t.keeper.open.is_some());
    let waited = t.run(1.0, |k| k.open.as_ref().is_some_and(|o| o.state == State::Shown));
    println!("the stage is there after {:.0} ms", waited * 1000.0);
    t.run(0.1, |_| false);
    assert!(is_half(first));
    t.picture("1-way");
    let saved = std::fs::read_to_string(t.folder.join("split.txt")).unwrap();
    assert_eq!(read(&saved).iter().map(|l| (l.0, l.1)).collect::<Vec<_>>(), [(first, std::process::id())]);
    t.run(0.4, |_| false);
    t.picture("2-choice");
    // The pictures show just what is seen of the windows: the light line at their upper edge begins at the left one.
    let line = |t: &Trial, y: i32| -> usize { t.pictures.last().unwrap().1[(y * t.view.size().0) as usize..].iter().take(600).filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230).count() };
    assert!(line(&t, 40) > 560, "all of its title is there: {}", line(&t, 40));
    assert!(is_near(t.at(0), t.half(Side::Left)), "{:?} and not {:?}", t.at(0), t.half(Side::Left));
    assert_eq!((t.at(1), t.at(2)), (homes[1], homes[2]), "the others are not touched");
    // It says something else: everything goes back.
    t.keeper.go_back();
    t.run(1.0, |k| k.open.is_none());
    assert!(t.keeper.open.is_none() && t.keeper.pairs.is_empty() && !is_half(first));
    assert_eq!(t.at(0), homes[0]);
    assert!(!t.folder.join("split.txt").exists());
    // Once more, and now the third one is chosen.
    t.keeper.begin(first, Side::Left);
    t.run(1.0, |k| k.open.as_ref().is_some_and(|o| o.ui.cover() >= 1.0));
    t.keeper.take(t.windows[2]);
    t.run(0.15, |_| false);
    t.picture("3-unfolds");
    t.run(1.5, |k| k.open.is_none());
    t.picture("4-both");
    assert!(is_near(t.at(0), t.half(Side::Left)) && is_near(t.at(2), t.half(Side::Right)), "{:?} {:?}", t.at(0), t.at(2));
    assert_eq!(t.order()[..4], [10, 2, 0, 11], "the bar, the new one, the first one, the ground, and then the rest");
    assert_eq!(all().len(), 1);
    // The bar is pulled further than the left window can follow.
    t.keeper.pairs[0].cut.drag(100.0);
    t.keeper.pairs[0].lay();
    t.run(1.5, |k| k.pairs[0].halves.iter().flatten().all(|h| h.goal.is_none()));
    t.picture("5-pulled");
    let least = LEAST_WIDTH - 2 * snap::border_of(first)[0];
    assert!((t.two().cut.at() - least as f32).abs() <= 1.0, "{} and not {least}", t.two().cut.at());
    assert!(is_near(t.at(0), t.half(Side::Left)) && is_near(t.at(2), t.half(Side::Right)));
    // A double click: both alike.
    let bar = t.two().bar.id();
    t.keeper.told(bar, Told::Double);
    t.run(1.5, |k| k.pairs[0].way.is_none() && k.pairs[0].halves.iter().flatten().all(|h| h.goal.is_none()));
    assert!((t.two().cut.half(Side::Left).w - t.two().cut.half(Side::Right).w).abs() <= 1.0);
    assert!(is_near(t.at(0), t.half(Side::Left)) && is_near(t.at(2), t.half(Side::Right)));
    // Somebody moves one of them a little: it comes back. Into the other half: they change places.
    snap::ask(first, shifted(whole_of(first).unwrap(), (60, 40)));
    t.run(0.1, |_| false);
    t.run(2.0, |k| k.pairs[0].stray.is_none() && k.pairs[0].halves.iter().flatten().all(|h| h.goal.is_none()) && k.pairs[0].strayed().is_none());
    let p = &t.keeper.pairs[0];
    assert!(is_near(t.at(0), t.half(Side::Left)), "{:?}, astray: {}, {:?}", t.at(0), p.stray.is_some(), p.restless);
    snap::ask(first, shifted(whole_of(first).unwrap(), (600, 10)));
    t.run(0.1, |_| false);
    t.run(3.0, |k| k.pairs[0].stray.is_none() && k.pairs[0].halves.iter().flatten().all(|h| h.goal.is_none()) && k.pairs[0].strayed().is_none());
    assert!(is_near(t.at(0), t.half(Side::Right)) && is_near(t.at(2), t.half(Side::Left)), "{:?} {:?}", t.at(0), t.at(2));
    // The way back, where it can be seen.
    t.keeper.part(first);
    t.run(1.0, |k| k.open.as_ref().is_some_and(|o| o.state == State::Shown));
    t.run(0.1, |_| false);
    t.picture("6-apart");
    t.run(1.5, |k| k.open.is_none());
    t.picture("7-after");
    assert_eq!((t.at(0), t.at(1), t.at(2)), (homes[0], homes[1], homes[2]));
    assert!(t.keeper.pairs.is_empty() && !t.folder.join("split.txt").exists());
}

/// What happens when one of the two goes, and after a crash; also on a small part of the desktop, for some seconds.
#[test]
#[ignore = "opens windows of its own for some seconds"]
fn whoever_is_left_goes_home() {
    let mut t = Trial::new("split-left");
    let homes: Vec<RECT> = (0..3).map(|i| t.at(i)).collect();
    let share = |t: &mut Trial, a: usize, b: usize| {
        t.keeper.begin(t.windows[a], Side::Right);
        t.run(1.0, |k| k.open.as_ref().is_some_and(|o| o.ui.cover() >= 1.0));
        t.keeper.take(t.windows[b]);
        t.run(1.8, |k| k.open.is_none());
        assert!(t.keeper.open.is_none() && is_near(t.at(a), t.half(Side::Right)) && is_near(t.at(b), t.half(Side::Left)));
    };
    // One is minimized: the other one goes home, and so does the first when it comes back.
    share(&mut t, 0, 1);
    let _ = unsafe { ShowWindow(hwnd(t.windows[0]), SW_MINIMIZE) };
    t.run(0.5, |_| false);
    assert!(t.keeper.pairs.is_empty() && t.at(1) == homes[1], "{:?}", t.at(1));
    let _ = unsafe { ShowWindow(hwnd(t.windows[0]), SW_RESTORE) };
    t.run(0.5, |_| false);
    assert_eq!(t.at(0), homes[0]);
    // Both are put away for a while and come back together, also when only one of them is asked for.
    share(&mut t, 0, 1);
    let ground = t.two().ground.id();
    for alone in [false, true] {
        t.keeper.park(ground);
        t.run(0.5, |_| false);
        assert!(t.keeper.pairs[0].parked && [0, 1].iter().all(|i| unsafe { IsIconic(hwnd(t.windows[*i])) }.as_bool()));
        assert!(all()[0].parked && on_ground(ground).is_none() && t.order().first() != Some(&10));
        if alone {
            let _ = unsafe { ShowWindow(hwnd(t.windows[1]), SW_RESTORE) };
        } else {
            t.keeper.bring(ground);
        }
        t.run(0.8, |_| false);
        assert!(!t.keeper.pairs[0].parked && is_near(t.at(0), t.half(Side::Right)) && is_near(t.at(1), t.half(Side::Left)), "{:?} {:?}", t.at(0), t.at(1));
    }
    t.keeper.part(t.windows[0]);
    t.run(2.5, |k| k.open.is_none());
    assert!(t.at(0) == homes[0] && t.at(1) == homes[1]);
    // One is maximized: it stays so, but remembers where it was.
    share(&mut t, 0, 1);
    let _ = unsafe { ShowWindow(hwnd(t.windows[1]), SW_MAXIMIZE) };
    t.run(0.4, |_| false);
    let _ = unsafe { ShowWindow(hwnd(t.windows[1]), SW_RESTORE) };
    t.run(0.3, |_| false);
    assert!(t.keeper.pairs.is_empty() && t.at(0) == homes[0] && t.at(1) == homes[1], "{:?} {:?}", t.at(0), t.at(1));
    // Orchard ends without a word: whoever finds the file puts them back.
    share(&mut t, 1, 2);
    let file = t.folder.join("split.txt");
    let copy = t.folder.join("copy.txt");
    std::fs::copy(&file, &copy).unwrap();
    std::mem::take(&mut t.keeper.pairs);
    restore_from(&copy);
    t.run(0.3, |_| false);
    assert_eq!((t.at(1), t.at(2)), (homes[1], homes[2]));
    assert!(!copy.exists());
    t.keeper.publish();
    // One is only hidden by its program, as those that go on without a window do: it is at home when it comes back.
    share(&mut t, 0, 2);
    let _ = unsafe { ShowWindow(hwnd(t.windows[0]), SW_HIDE) };
    t.run(0.4, |_| false);
    let _ = unsafe { ShowWindow(hwnd(t.windows[0]), SW_SHOWNA) };
    t.run(0.1, |_| false);
    assert!(t.keeper.pairs.is_empty() && t.at(0) == homes[0] && t.at(2) == homes[2], "{:?} {:?}", t.at(0), t.at(2));
    // One is closed while it unfolds: the other one is not left alone on black ground.
    t.keeper.begin(t.windows[0], Side::Left);
    t.run(1.0, |k| k.open.as_ref().is_some_and(|o| o.ui.cover() >= 1.0));
    t.keeper.take(t.windows[1]);
    t.run(0.1, |_| false);
    let _ = unsafe { DestroyWindow(hwnd(t.windows[1])) };
    t.run(2.5, |k| k.open.is_none());
    t.run(0.3, |_| false);
    assert!(t.keeper.open.is_none() && t.keeper.pairs.is_empty() && t.at(0) == homes[0], "{:?}", t.at(0));
    // One is closed.
    share(&mut t, 0, 2);
    let _ = unsafe { DestroyWindow(hwnd(t.windows[0])) };
    t.run(0.4, |_| false);
    assert!(t.keeper.pairs.is_empty() && t.at(2) == homes[2]);
}

#[test]
fn the_window_menu_can_offer_both_sides_or_an_exit() {
    use super::super::{Command, split_item};
    let row = split_item(42, false, false, false).unwrap();
    assert!(matches!(row.more[0].command, Some(Command::Split(42, Some(Side::Left)))));
    assert!(matches!(row.more[1].command, Some(Command::Split(42, Some(Side::Right)))));
    assert!(matches!(split_item(42, true, true, false).unwrap().command, Some(Command::Split(42, None))));
    assert!(split_item(0, false, false, false).is_none());
    assert!(split_item(42, true, false, false).is_none());
    assert!(split_item(42, false, true, true).is_none());
}
