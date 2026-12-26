use super::*;

const NET: Net = Net { via: Via::Cable, internet: true };

fn window() -> Window {
    Window::new(Prefs::default(), Facts { battery: false, sound: true, net: NET }, false, 900.0, &mut Text::new())
}

fn click(w: &mut Window, place: impl Fn(&Window) -> Rect) -> Option<Act> {
    let r = place(w);
    w.press(r.cx(), r.cy());
    w.release(Some((r.cx(), r.cy())))
}

fn run(w: &mut Window, seconds: f32) {
    (0..(seconds * 1000.0).round() as usize).for_each(|_| {
        w.step(0.001);
    });
}

#[test]
fn settings_survive_the_way_through_a_file() {
    let clock = Clock { date: Date::Never, weekday: false, analog: true, hours24: Some(false), ampm: false, flash: true, seconds: true };
    let signs = Signs { search: false, network: true, battery: false, sound: false, controls: true };
    for hide in Hide::ALL {
        let p = Prefs { hide, ground: true, signs, clock };
        let mut back = Prefs::default();
        p.lines().iter().for_each(|(k, v)| back.take(k, v));
        assert_eq!(back, p);
        p.lines().iter().for_each(|(k, v)| assert!(!k.is_empty() && !v.is_empty()));
    }
}

#[test]
fn nonsense_changes_nothing() {
    let mut p = Prefs { hide: Hide::Never, ground: true, ..Prefs::default() };
    let before = p;
    for (key, _) in before.lines() {
        for value in ["", "maybe", "YES!", "\u{0}", "-1"] {
            p.take(key, value);
        }
    }
    p.take("bar_unheard_of", "yes");
    assert_eq!(p, before);
    p.take("clock_24h", "auto");
    assert_eq!(p.clock.hours24, None);
}

#[test]
fn only_what_was_changed_is_written() {
    let old = Prefs::default();
    let mut new = old;
    assert!(new.changes(&old).is_empty());
    (new.ground, new.clock.seconds) = (true, true);
    assert_eq!(new.changes(&old), [("bar_background", "yes"), ("clock_seconds", "yes")]);
}

#[test]
fn it_is_laid_out_like_the_page_of_the_mac() {
    let w = window();
    // Pixels of frames 4919 and 21367, from the middle of one row to the next, and of what stands in them.
    let near = |points: f32, pixels: f32| assert!((points - pixels * 1.081).abs() < 1.3, "{points} and not {}", pixels * 1.081);
    near(w.sign_row(3) - w.sign_row(1), 78.0);
    near(w.switch_rect(Switch::Seconds).cy() - w.switch_rect(Switch::Flash).cy(), 34.0);
    near(w.sheet_rect().w, 425.0);
    near(w.cards()[0].w, 387.0);
    near(w.cards()[0].h, 66.0);
    near(w.cards()[1].y - w.cards()[0].bottom(), 50.5);
    near(w.cards()[0].right() - w.switch_rect(Switch::Weekday).right(), 8.0);
    near(w.list().right() - w.options_rect().right(), 8.0);
    near(w.sheet_rect().bottom() - w.done_rect().bottom(), 17.0);
    near(w.check_rect(1).cx() - w.list().x, 18.0);
    near(w.general().right() - w.disc(Spot::Hide).cx(), 19.0);
}

#[test]
fn all_of_it_fits_in_both_languages() {
    let mut text = Text::new();
    let mut wide = |s: &str| text.line(s, 13.0, Weight::Regular).width;
    // The tests of other parts read Russian texts at the same time: the language stays as it is.
    let names = ["Автоматически скрывать и показывать строку меню", "Automatically hide and show the menu bar"].map(&mut wide);
    let values = ["Только на рабочем столе", "In Full Screen Only"].map(&mut wide);
    let w = window();
    let g = w.general();
    for (name, value) in names.into_iter().zip(values) {
        assert!(name < 340.0 && g.x + IN + name + 14.0 < w.disc(Spot::Hide).x - 11.5 - value - 8.0, "{name} {value}");
    }
    assert!(w.style_rect(false).x > w.cards()[1].x + 100.0 && w.style_rect(true).right() < w.cards()[1].right());
    let (s, (width, height)) = (w.sheet_rect(), w.size());
    // Also while the sheet goes too far.
    assert!(s.y > 20.0 && s.bottom() + 9.7 < height && s.right() < width);
    assert!(w.most() <= 0.0 && w.list().bottom() < height);
}

#[test]
fn the_sheet_comes_and_goes_as_on_the_recording() {
    // The upper edge of the button on frames 21358 to 21367, in pixels, and the red of the window beside the sheet.
    let came = [(0.033, 730.0, 218.0), (0.067, 736.0, 212.0), (0.1, 742.0, 207.0), (0.133, 746.0, 202.0), (0.2, 752.0, 191.0), (0.267, 744.0, 191.0), (0.333, 743.0, 191.0)];
    let mut w = window();
    assert_eq!(click(&mut w, |w| w.options_rect()), None);
    assert!(w.has_sheet());
    let mut now = 0.0;
    for (at, y, red) in came {
        run(&mut w, at - now);
        now = at;
        let way = w.sheet.as_ref().unwrap().way();
        assert!((way.drop / 1.081 + 743.0 - y).abs() < 0.8, "at {at}: {}", way.drop);
        assert!((233.0 - 42.0 * way.dim - red).abs() < 2.5, "at {at}: {}", way.dim);
        assert!(way.there > 0.69);
    }
    run(&mut w, 1.0);
    assert!(!w.step(0.01));
    // Frames 23164 to 23172: its upper edge, how much of it was left and the same red. Until then the button is blue.
    let went = [(0.033, 259.5, 0.76, 203.0), (0.067, 254.0, 0.66, 208.0), (0.1, 248.5, 0.56, 213.4), (0.167, 239.0, 0.30, 223.0)];
    click(&mut w, |w| w.done_rect());
    assert!(!w.has_sheet() && w.spot(300.0, 300.0).is_none(), "it does not answer any more");
    run(&mut w, LINGER);
    now = 0.0;
    for (at, y, there, red) in went {
        run(&mut w, at - now);
        now = at;
        let way = w.sheet.as_ref().unwrap().way();
        assert!((way.drop / 1.081 + 265.0 - y).abs() < 1.6, "at {at}: {}", way.drop);
        assert!((way.there - there).abs() < 0.035 && (230.0 - 39.0 * way.dim - red).abs() < 1.6, "at {at}: {way:?}");
    }
    run(&mut w, 0.12);
    assert!(!w.covered());
}

#[test]
fn every_control_changes_what_it_says() {
    let mut w = window();
    for (i, s) in SIGNS.into_iter().enumerate() {
        assert_eq!(w.spot(w.check_rect(i).cx(), w.check_rect(i).cy()), Some(Spot::Sign(s)));
        assert_eq!(click(&mut w, |w| w.check_rect(i)), Some(Act::Changed));
    }
    let s = w.prefs.signs;
    assert!(!s.search && !s.network && !s.battery && !s.sound && !s.controls);
    assert_eq!(click(&mut w, |w| w.switch_rect(Switch::Ground)), Some(Act::Changed));
    assert!(w.prefs.ground);
    // Let go somewhere else: nothing happens.
    let r = w.switch_rect(Switch::Ground);
    w.press(r.cx(), r.cy());
    assert_eq!(w.release(Some((r.cx() - 200.0, r.cy()))), None);
    w.press(r.cx(), r.cy());
    assert_eq!(w.release(None), None);
    assert!(w.prefs.ground && !w.knobs.iter().any(|k| k.held));

    click(&mut w, |w| w.options_rect());
    assert_eq!(click(&mut w, |w| w.switch_rect(Switch::Hours24)), Some(Act::Changed));
    assert_eq!(w.prefs.clock.hours24, Some(false));
    assert_eq!(click(&mut w, |w| w.switch_rect(Switch::AmPm)), Some(Act::Changed));
    assert!(!w.prefs.clock.ampm);
    assert_eq!(click(&mut w, |w| w.switch_rect(Switch::Seconds)), Some(Act::Changed));
    assert!(w.prefs.clock.seconds);
    assert_eq!(click(&mut w, |w| w.style_rect(true)), Some(Act::Changed));
    assert_eq!(click(&mut w, |w| w.style_rect(true)), None, "it is that already");
    // With hands the rest is pale and deaf (scene 213), but keeps what it was.
    assert_eq!(click(&mut w, |w| w.switch_rect(Switch::Seconds)), None);
    assert_eq!(click(&mut w, |w| w.disc(Spot::Date)), None);
    assert!(w.prefs.clock.seconds && w.prefs.clock.analog);
    // The window behind the sheet does not answer.
    assert_eq!(w.spot(w.light_rect(0).cx(), w.light_rect(0).cy()), Some(Spot::Title));
}

#[test]
fn with_24_hours_nobody_is_asked_about_the_half_of_the_day() {
    let mut w = window();
    w.prefs.clock.hours24 = Some(true);
    assert!(!w.lives(Switch::AmPm) && w.lives(Switch::Hours24) && w.lives(Switch::Flash));
}

#[test]
fn a_choice_opens_a_menu_over_its_button() {
    let mut w = window();
    let Some(Act::Open(m)) = click(&mut w, |w| w.disc(Spot::Hide)) else { panic!("no menu") };
    assert_eq!((m.now, m.right), (Choice::Hide(Hide::FullScreen), w.disc(Spot::Hide).right()));
    assert_eq!(m.rows().iter().position(|r| r.1 == m.now), Some(2));
    assert!(!w.chosen(None) && w.chosen(Some(Choice::Hide(Hide::Never))) && w.prefs.hide == Hide::Never);
    // The grey under it goes a moment later.
    assert!(w.step(0.03));
    w.point(None);
    run(&mut w, 0.3);
    assert!(!w.step(0.01));
}

#[test]
fn on_a_low_display_it_scrolls() {
    let mut text = Text::new();
    let mut w = Window::new(Prefs::default(), Facts::default(), false, 330.0, &mut text);
    assert!(w.size().1 == 330.0 && w.most() > 100.0);
    w.wheel(-100.0);
    assert_eq!(w.light.value(), 1.0, "the bar is there at once");
    run(&mut w, 0.6);
    assert!((w.scroll.value - w.most()).abs() < 0.1 && w.list().bottom() < 330.0 - SIDE + 1.0);
    // It stays for a moment and goes as on scene 211: its red is 123 on the page of 254.
    while w.calm < BAR_STAY {
        w.step(0.001);
    }
    let mut now = 0.0;
    for (at, red) in [(0.033, 130.0), (0.067, 150.0), (0.1, 178.0), (0.133, 206.0), (0.167, 232.0), (0.2, 249.0)] {
        run(&mut w, at - now);
        now = at;
        let is = 254.0 - 131.0 * w.light.value();
        assert!((is - red).abs() < 4.0, "at {at}: {is}, seen {red}");
    }
    run(&mut w, 0.1);
    assert!(!w.step(0.01));
    w.wheel(100.0);
    run(&mut w, 1.0);
    assert_eq!(w.scroll.value, 0.0);
}

#[test]
fn it_is_drawn_whole_in_both_colours() {
    let mut text = Text::new();
    let behind = crate::gfx::glass::Backdrop::flat([90, 160, 120]);
    for dark in [false, true] {
        let mut w = Window::new(Prefs::default(), Facts { battery: false, sound: true, net: NET }, dark, 900.0, &mut text);
        let (pw, ph) = (w.size().0 as i32, w.size().1 as i32);
        let mut c = crate::gfx::canvas::Canvas::new(pw, ph);
        let mut base = Base::new(&w, &behind, (300.0, 200.0), 1.0, &mut text);
        w.paint(&mut c, &mut text, &mut base, 1.0);
        let at = |c: &crate::gfx::canvas::Canvas, x: f32, y: f32| c.px[y as usize * pw as usize + x as usize];
        let page = at(&c, 300.0, w.note().y - 40.0);
        assert!(if dark { page[1] < 60 } else { page[1] > 246 }, "{page:?}");
        assert_eq!((page[3], at(&c, 0.0, 0.0)[3]), (255, 0), "it has round corners");
        assert!(at(&c, w.light_rect(0).cx(), w.light_rect(0).cy())[2] > 240);
        // With the sheet: the window gets darker, and its boxes lose their blue.
        let check = |w: &Window, c: &crate::gfx::canvas::Canvas| at(c, w.check_rect(0).x + 2.0, w.check_rect(0).cy() - 3.0);
        assert!(check(&w, &c)[0] > 200 && check(&w, &c)[2] < 60);
        click(&mut w, |w| w.options_rect());
        run(&mut w, 0.5);
        w.paint(&mut c, &mut text, &mut base, 1.0);
        assert!(at(&c, 20.0, 300.0)[1] < page[1] && check(&w, &c)[0].abs_diff(check(&w, &c)[2]) < 12);
        assert!(at(&c, w.done_rect().x + 6.0, w.done_rect().cy())[0] > 230);
        for p in &c.px {
            assert!(p[..3].iter().all(|v| *v <= p[3].saturating_add(1)), "{p:?}");
        }
    }
}
