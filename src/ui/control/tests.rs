use super::*;

const SCREEN: (f32, f32) = (1440.0, 900.0);

fn state() -> State {
    let output = |n: usize| Output { id: n.to_string(), name: format!("Колонки {n}"), current: n == 0, ..Output::default() };
    State {
        wifi: Some((true, "Домашняя сеть".into())),
        bluetooth: Some(true),
        focus: Some(false),
        sound: Some(0.5),
        display: Some(1.0),
        mic: Some(true),
        night: Some(false),
        outputs: (0..9).map(output).collect(),
        ..State::default()
    }
}

fn center() -> Center {
    let mut c = Center::new(state(), Layout::default(), SCREEN);
    run(&mut c, 1.0);
    c
}

fn run(c: &mut Center, seconds: f32) {
    (0..(seconds * 1000.0).round() as usize).for_each(|_| {
        c.step(0.001);
    });
}

fn click(c: &mut Center, x: f32, y: f32) -> Option<Act> {
    assert_eq!(c.press(x, y), None);
    c.release(x, y)
}

fn rect(c: &Center, k: Kind) -> Rect {
    c.find(k).unwrap().rect()
}

#[test]
fn the_grid_is_the_one_of_the_mac() {
    let c = center();
    // Edges in points, measured from the right end and the top of the grid in frame 102.
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1.6, "{a} {b}");
    near(c.right - rect(&c, Kind::Wifi).x, 291.0);
    near(c.right - rect(&c, Kind::Media).x, 139.4);
    near(rect(&c, Kind::Media).h, 139.4);
    near(rect(&c, Kind::Bluetooth).y - c.top, 76.2);
    near(rect(&c, Kind::Dark).y - c.top, 227.9);
    near(rect(&c, Kind::Sound).y - c.top, 303.4);
    near(rect(&c, Kind::Display).y - c.top, 379.6);
    near(c.more.y - rect(&c, Kind::Display).bottom(), 16.0);
}

#[test]
fn nothing_overlaps_and_everything_is_in_the_window() {
    let mut c = center();
    for sound in [None, Some(0.3)] {
        c.set_state(State { sound, ..state() });
        let all: Vec<Rect> = c.tiles.iter().map(|t| t.goal()).chain([c.more]).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|b| a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y));
            let w = c.window();
            assert!(a.x > w.x + 20.0 && a.right() < w.right() && a.y > w.y && a.bottom() < w.bottom() - 20.0);
        }
    }
    let w = c.window();
    c.unfold(Kind::Sound);
    run(&mut c, 2.0);
    assert!(c.panel().x > w.x + 20.0 && c.panel().bottom() < w.bottom() - 20.0);
    assert_eq!(c.window(), w, "it does not change while it is open");
    let r = c.reach();
    assert!((r.x, r.y, r.w) == (w.x, w.y, w.w) && r.h >= w.h && r.bottom() <= SCREEN.1);
}

#[test]
fn it_appears_and_goes_as_on_the_mac() {
    // How much of the white disc for Wi-Fi was there, in frames 95 to 107 of a recording of 26.1.
    let coming = [(0.025, 0.155), (0.042, 0.35), (0.058, 0.534), (0.075, 0.68), (0.100, 0.816), (0.133, 0.903), (0.183, 0.971)];
    // And in frames 446 to 455, while it went.
    let going = [(0.025, 0.721), (0.058, 0.567), (0.083, 0.471), (0.117, 0.337), (0.150, 0.192), (0.183, 0.067)];
    let mut c = Center::new(state(), Layout::default(), SCREEN);
    let check = |c: &mut Center, seen: &[(f32, f32)]| {
        let mut now = 0.0;
        for &(at, part) in seen {
            run(c, at - now);
            now = at;
            assert!((c.opacity() - part).abs() < 0.035, "at {at}: {}, seen {part}", c.opacity());
        }
    };
    check(&mut c, &coming);
    run(&mut c, 1.0);
    assert_eq!(c.opacity(), 1.0);
    c.close();
    assert_eq!(c.opacity(), 1.0);
    check(&mut c, &going);
    assert!(!c.gone());
    run(&mut c, 0.02);
    assert!(c.gone() && c.opacity() == 0.0);
}

#[test]
fn the_tile_grows_into_the_panel_as_on_the_mac() {
    // The part of the way its upper edge had gone, in frames 2133 to 2136; it began 19 ms after the one before.
    let (mut c, seen) = (center(), [(0.064, 0.335), (0.147, 0.765), (0.230, 0.945), (0.314, 0.975)]);
    c.unfold(Kind::Sound);
    let (from, to) = (c.panel().y, c.panel_goal().y);
    let mut now = 0.0;
    for (at, part) in seen {
        run(&mut c, at - now);
        now = at;
        let gone = (c.panel().y - from) / (to - from);
        assert!((gone - part).abs() < 0.03, "at {at}: {gone}, seen {part}");
    }
    // What was left of the other tiles in the same frames.
    let mut c = center();
    c.unfold(Kind::Sound);
    run(&mut c, 0.147);
    assert!((c.others.value - 0.35).abs() < 0.05, "{}", c.others.value);
}

#[test]
fn the_sign_switches_and_the_rest_of_the_tile_leads_on() {
    let mut c = center();
    let r = rect(&c, Kind::Wifi);
    assert_eq!(click(&mut c, r.x + 30.0, r.cy()), Some(Act::Toggle(Kind::Wifi)));
    assert!(!c.state.wifi.as_ref().unwrap().0);
    // Sharing can only be looked at, Do Not Disturb has a page.
    let r = rect(&c, Kind::Share);
    assert_eq!(click(&mut c, r.x + 30.0, r.cy()), Some(Act::Details(Kind::Share)));
    let r = rect(&c, Kind::Focus);
    assert_eq!(click(&mut c, r.x + 100.0, r.cy()), Some(Act::Details(Kind::Focus)));
    let r = rect(&c, Kind::Shot);
    assert_eq!(click(&mut c, r.cx(), r.cy()), Some(Act::Run(Kind::Shot)));
    // Let go somewhere else: nothing happens.
    c.press(r.cx(), r.cy());
    assert_eq!(c.release(r.cx() + UNIT + GAP, r.cy()), None);
    // The large tile with the music has three buttons.
    let r = rect(&c, Kind::Media);
    assert_eq!(click(&mut c, r.x + 33.0, r.y + 112.0), Some(Act::Previous));
    assert_eq!(click(&mut c, r.x + 106.0, r.y + 112.0), Some(Act::Next));
}

#[test]
fn stage_manager_has_a_tile_once_it_is_known() {
    let mut c = center();
    let display = rect(&c, Kind::Display);
    assert!(c.find(Kind::Stage).is_none());
    c.set_state(State { stage: Some(false), ..state() });
    let r = rect(&c, Kind::Stage);
    assert!(rect(&c, Kind::Display) == display && r.y > display.bottom() && c.window().bottom() > c.more.bottom() + 20.0);
    // It leads nowhere: all of it is the switch.
    for (x, on) in [(20.0, true), (110.0, false)] {
        assert_eq!(click(&mut c, r.x + x, r.cy()), Some(Act::Toggle(Kind::Stage)));
        assert_eq!(c.state.stage, Some(on));
    }
}

#[test]
fn a_cable_cannot_be_switched_off_from_here() {
    let mut c = center();
    let r = rect(&c, Kind::Wifi);
    // Without an adapter for Wi-Fi there is no list either: it leads to the page about the cable.
    c.set_state(State { net: Net { via: Via::Cable, internet: true }, wifi: None, ..state() });
    assert_eq!(click(&mut c, r.x + 30.0, r.cy()), Some(Act::Details(Kind::Wifi)));
    c.set_state(State { net: Net { via: Via::Cable, internet: true }, ..state() });
    assert_eq!(click(&mut c, r.x + 30.0, r.cy()), None);
    assert!(c.open_panel() == Some(Kind::Wifi) && c.state.wifi.as_ref().unwrap().0, "Wi-Fi stays as it is");
    assert_eq!(c.sheet().rows[0].name, "Ethernet");
}

#[test]
fn a_slider_follows_the_pointer_also_off_the_tile() {
    let mut c = center();
    let (a, b, y) = c.track(Kind::Display).unwrap();
    assert_eq!(c.press((a + b) * 0.5, y), Some(Act::Level(Kind::Display, 0.5)));
    assert_eq!(c.point(a - 300.0, y + 200.0, true), Some(Act::Level(Kind::Display, 0.0)));
    // News that is already old does not pull it back.
    c.set_state(state());
    assert_eq!(c.state.display, Some(0.0));
    run(&mut c, 0.3);
    assert_eq!(c.grip.1.glass(), 1.0, "in the hand it is glass");
    assert_eq!(c.point(b, y, false), None);
    assert_eq!(c.point(b, y, true), None, "it was let go");
    run(&mut c, 0.3);
    assert_eq!(c.grip.1.glass(), 0.0);
    c.set_state(state());
    assert_eq!(c.state.display, Some(1.0));
    // The knob is taken where it is touched: that alone changes nothing.
    c.set_state(State { display: Some(0.5), ..state() });
    assert_eq!(c.press((a + b) * 0.5 + 5.0, y), None);
    let Some(Act::Level(_, v)) = c.point((a + b) * 0.5 + 15.0, y, true) else { panic!("it moves") };
    assert!((v - 0.5 - 10.0 / (b - a - CONTROL.knob.0)).abs() < 1e-4, "{v}");
}

#[test]
fn the_wheel_turns_what_is_under_it() {
    let mut c = center();
    let r = rect(&c, Kind::Sound);
    assert_eq!(c.wheel(r.cx(), r.cy(), 1), Some(Act::Level(Kind::Sound, 0.5625)));
    assert_eq!(c.wheel(r.cx(), r.cy(), -100), Some(Act::Level(Kind::Sound, 0.0)));
    assert_eq!(c.wheel(r.cx(), r.cy(), -1), None, "it is at the end");
    assert_eq!(c.wheel(10.0, 10.0, 1), None);
    // A list has nothing to turn.
    c.unfold(Kind::Bluetooth);
    run(&mut c, 1.0);
    assert_eq!(c.wheel(c.panel().cx(), c.panel().cy(), 1), None);
}

#[test]
fn the_panel_opens_chooses_and_goes_back() {
    let mut c = center();
    let r = rect(&c, Kind::Sound);
    assert_eq!(click(&mut c, r.right() - 26.0, r.y + 41.0), None);
    assert_eq!(c.open_panel(), Some(Kind::Sound));
    run(&mut c, 1.5);
    let (x, y) = (c.panel().cx(), c.row_middle(2));
    assert_eq!(click(&mut c, x, y), Some(Act::Output(2)));
    assert!(c.state.outputs[2].current && !c.state.outputs[0].current);
    let last = c.panel().bottom() - 12.0;
    assert_eq!(click(&mut c, x, last), Some(Act::More(Kind::Sound)));
    assert!(c.collapse() && !c.collapse());
    run(&mut c, 1.5);
    assert!((c.panel().y - r.y).abs() < 0.5 && c.others.value == 1.0 && c.open_panel().is_none());
    // From the menu bar there is no grid to go back to.
    let mut c = Center::panel_of(Kind::Sound, state(), SCREEN, 1100.0);
    assert!(!c.collapse() && c.expanded && c.window().x < 1100.0);
    assert_eq!(c.sheet().rows.len(), MOST_ROWS);
}

#[test]
fn every_panel_grows_out_of_its_tile_in_every_size() {
    for kind in [Kind::Sound, Kind::Display, Kind::Wifi, Kind::Bluetooth, Kind::Timer] {
        for &size in kind.about().sizes {
            let mut c = Center::new(state(), Layout(vec![Placed { kind: Kind::Lock, size: Size::Small }, Placed { kind, size }]), SCREEN);
            run(&mut c, 1.0);
            let r = rect(&c, kind);
            // Wherever the name of the tile is. A small one that is switched does just that.
            let act = click(&mut c, r.right() - 14.0, r.y + 15.0);
            if size == Size::Small && matches!(kind, Kind::Wifi | Kind::Bluetooth) {
                assert_eq!(act, Some(Act::Toggle(kind)));
                continue;
            }
            assert_eq!((act, c.open_panel()), (None, Some(kind)), "{kind:?} {size:?}");
            assert!((c.panel().x - r.x).abs() < 0.01 && (c.panel().w - r.w).abs() < 0.01, "it begins as the tile");
            run(&mut c, 1.5);
            let p = c.panel();
            assert!(p.w == PANEL && p.bottom() < SCREEN.1 && (p.bottom() - c.row_middle(c.sheet().rows.len() - 1) - AFTER_ROWS).abs() < 0.1);
            assert!(c.collapse());
            run(&mut c, 1.5);
            assert!((c.panel().x - r.x).abs() < 0.2 && (c.panel().h - r.h).abs() < 0.2);
        }
    }
}

#[test]
fn a_known_network_is_joined_and_another_one_leads_on() {
    let mut c = center();
    let net = |name: &str, profile: Option<&str>, link| Network { name: name.into(), profile: profile.map(String::from), signal: 2, locked: true, link };
    let networks = Some(vec![net("Дом", Some("Дом"), Link::On), net("Дача", Some("Дача 2"), Link::Off), net("Соседи", None, Link::Off)]);
    c.set_state(State { networks, ..state() });
    c.unfold(Kind::Wifi);
    run(&mut c, 1.5);
    let mut choose = |i: usize| {
        let (x, y) = (c.panel().cx(), c.row_middle(i));
        (click(&mut c, x, y), c.state.networks.as_ref().unwrap()[i].link)
    };
    assert_eq!(choose(0), (None, Link::On), "it is connected");
    assert_eq!(choose(1), (Some(Act::Join(1)), Link::Joining));
    assert_eq!(choose(1), (None, Link::Joining), "once is enough");
    assert_eq!(choose(2), (Some(Act::Join(2)), Link::Off), "for that Windows has to ask for the password");
    // The switch next to the title.
    let r = c.switch_rect();
    assert_eq!(click(&mut c, r.cx(), r.cy()), Some(Act::Toggle(Kind::Wifi)));
    assert!(c.sheet().rows.len() == 1 && c.sheet().rows[0].act.is_none());
}

#[test]
fn a_network_that_moves_under_the_pointer_is_not_joined() {
    let net = |name: &str| Network { name: name.into(), profile: Some(name.into()), signal: 2, locked: true, link: Link::Off };
    let mut c = center();
    c.unfold(Kind::Wifi);
    c.set_state(State { networks: Some(vec![net("Дача"), net("Дом")]), ..state() });
    run(&mut c, 1.0);
    let (x, y) = (c.panel().x + 100.0, c.row_middle(0));
    c.press(x, y);
    // The list comes again every other second, and another network is the strongest now.
    c.set_state(State { networks: Some(vec![net("Кафе"), net("Дача"), net("Дом")]), ..state() });
    assert_eq!(c.release(x, y), None);
    c.press(x, y);
    c.set_state(State { networks: Some(vec![net("Кафе"), net("Дом")]), ..state() });
    assert_eq!(c.release(x, y), Some(Act::Join(0)), "the same one in the same place");
}

#[test]
fn a_paired_device_is_connected_only_where_windows_lets_us() {
    let gadget = |ours, link| Gadget { name: "Вещь".into(), ours, link, ..Gadget::default() };
    let mut c = center();
    c.set_state(State { gadgets: Some(vec![gadget(true, Link::Off), gadget(false, Link::Off)]), ..state() });
    c.unfold(Kind::Bluetooth);
    run(&mut c, 1.5);
    for (i, link) in [(0, Link::Joining), (1, Link::Off)] {
        let (x, y) = (c.panel().cx(), c.row_middle(i));
        assert_eq!(click(&mut c, x, y), Some(Act::Connect(i)));
        assert_eq!(c.state.gadgets.as_ref().unwrap()[i].link, link);
    }
}

#[test]
fn a_timer_is_started_from_its_panel_and_stopped_there() {
    let mut c = Center::new(state(), Layout(vec![Placed { kind: Kind::Timer, size: Size::Wide }]), SCREEN);
    run(&mut c, 1.0);
    let r = rect(&c, Kind::Timer);
    assert_eq!(click(&mut c, r.x + 30.0, r.cy()), None);
    run(&mut c, 1.5);
    let (x, y) = (c.panel().cx(), c.row_middle(2));
    assert_eq!(click(&mut c, x, y), Some(Act::Timer(5)));
    assert_eq!(c.open_panel(), None, "it goes back into its tile");
    c.set_clock(Moment::default(), Some(299.6));
    assert_eq!((c.state.note(Kind::Timer).as_ref(), c.state.on(Kind::Timer)), ("5:00", Some(true)));
    // What the thread with the news of Windows knows nothing about stays.
    c.set_state(state());
    assert_eq!(c.state.timer, Some(299.6));
    run(&mut c, 1.5);
    click(&mut c, r.x + 30.0, r.cy());
    run(&mut c, 1.5);
    let (x, y) = (c.panel().cx(), c.row_middle(0));
    assert_eq!(click(&mut c, x, y), Some(Act::Timer(0)));
}

// ---- arranging the tiles

fn editing() -> Center {
    let mut c = center();
    let p = c.more;
    assert_eq!(click(&mut c, p.cx(), p.cy()), Some(Act::Edit));
    c.set_editing(true);
    run(&mut c, 1.0);
    c
}

#[test]
fn the_free_places_and_the_buttons_come_when_the_tiles_are_arranged() {
    let mut c = editing();
    // Frame 328: two rows of four below the last tile.
    assert_eq!(c.free().len(), 8);
    assert!((c.free()[0].y - rect(&c, Kind::Display).bottom() - GAP).abs() < 0.1);
    // Nothing is switched now.
    let r = rect(&c, Kind::Wifi);
    assert_eq!(click(&mut c, r.x + 40.0, r.cy()), None);
    assert!(c.state.wifi.as_ref().unwrap().0 && !c.expanded);
    assert_eq!(c.wheel(rect(&c, Kind::Sound).cx(), rect(&c, Kind::Sound).cy(), 1), None);
    // The button sits on the corner of its tile.
    assert_eq!(click(&mut c, r.x + 7.0, r.y + 7.0), Some(Act::Arranged));
    assert!(!c.layout.has(Kind::Wifi) && c.find(Kind::Wifi).is_none());
    assert!(c.tiles.iter().any(|t| t.kind == Kind::Wifi && t.going), "it fades");
    run(&mut c, 0.5);
    assert!(!c.tiles.iter().any(|t| t.kind == Kind::Wifi));
    assert!((rect(&c, Kind::Bluetooth).y - c.top).abs() < 0.5, "the others have closed up");
    c.set_editing(false);
    run(&mut c, 0.5);
    assert!(c.window() == c.content() && c.inside(c.more.cx(), c.more.cy()));
}

#[test]
fn a_tile_in_the_hand_pushes_the_others_aside_and_flies_home() {
    let mut c = editing();
    let (from, to) = (rect(&c, Kind::Dark), rect(&c, Kind::Cast));
    c.press(from.cx() + 9.0, from.cy());
    assert_eq!(c.point(from.cx() + 11.0, from.cy(), true), None);
    assert!(!c.is_carrying(), "a hand that trembles does not take it");
    c.point(to.cx() + 9.0, to.cy() + 3.0, true);
    assert!(c.is_carrying());
    let hand = c.hand().unwrap();
    assert!((hand.cx() - to.cx()).abs() < 0.01 && (hand.cy() - to.cy() - 3.0).abs() < 0.01);
    run(&mut c, 1.0);
    assert!((rect(&c, Kind::Shot).x - from.x).abs() < 0.1 && (rect(&c, Kind::Cast).x - to.x + 76.0).abs() < 0.1);
    assert!(c.free().contains(&to), "its place is kept free");
    // Without a move nothing trembles.
    let before = c.layout.clone();
    c.point(to.cx() + 11.0, to.cy(), true);
    assert_eq!(c.layout, before);
    assert_eq!(c.point(to.cx() + 11.0, to.cy(), false), Some(Act::Arranged));
    assert!(!c.is_carrying() && c.hand().is_some(), "it is on its way");
    run(&mut c, 1.0);
    assert!(c.hand().is_none() && rect(&c, Kind::Dark) == to);
    assert_eq!(c.layout.0.iter().map(|p| p.kind).skip(5).take(4).collect::<Vec<_>>(), [Kind::Shot, Kind::Overview, Kind::Cast, Kind::Dark]);
}

#[test]
fn a_tile_that_is_put_back_or_let_go_elsewhere_changes_nothing() {
    let mut c = editing();
    let before = c.layout.clone();
    let r = rect(&c, Kind::Media);
    c.press(r.cx(), r.cy());
    c.point(r.cx(), r.cy() + 300.0, true);
    assert_ne!(c.layout, before);
    // Escape.
    assert_eq!(c.let_go(true), None);
    assert_eq!(c.layout, before);
    run(&mut c, 1.0);
    assert!(rect(&c, Kind::Media) == r && c.hand().is_none());
    // Far away from the grid a tile that was on it goes back as well.
    c.press(r.cx(), r.cy());
    c.point(200.0, 700.0, true);
    assert_eq!(c.point(200.0, 700.0, false), None);
    run(&mut c, 1.0);
    assert!(c.layout == before && rect(&c, Kind::Media) == r);
}

#[test]
fn a_tile_from_the_gallery_joins_only_over_the_grid() {
    let mut c = editing();
    let new = Placed { kind: Kind::Lock, size: Size::Small };
    let lies = Rect::new(600.0, 300.0, 63.0, 63.0);
    c.take_new(new, lies, (620.0, 330.0));
    c.point(640.0, 330.0, true);
    assert!(c.is_carrying() && !c.layout.has(Kind::Lock));
    let over = rect(&c, Kind::Share);
    c.point(over.x + 20.0, over.y + 30.0, true);
    assert!(c.layout.has(Kind::Lock));
    c.point(640.0, 330.0, true);
    assert!(!c.layout.has(Kind::Lock), "it has left again");
    assert_eq!(c.point(640.0, 330.0, false), None);
    run(&mut c, 0.5);
    assert!(c.hand().is_none());
    c.take_new(new, lies, (620.0, 330.0));
    c.point(over.x + 20.0, over.y + 30.0, true);
    assert_eq!(c.point(over.x + 20.0, over.y + 30.0, false), Some(Act::Arranged));
    run(&mut c, 1.0);
    assert!((rect(&c, Kind::Lock).x - over.x).abs() < 1.0 && (rect(&c, Kind::Lock).y - over.y).abs() < 1.0);
}

#[test]
fn a_click_in_the_gallery_adds_a_tile_as_long_as_there_is_room() {
    let mut c = editing();
    assert!(c.add(Placed { kind: Kind::Lock, size: Size::Small }));
    assert_eq!(c.find(Kind::Lock).unwrap().there.even(), 0.0, "it appears");
    run(&mut c, 1.0);
    assert!((rect(&c, Kind::Lock).y - rect(&c, Kind::Display).bottom() - GAP).abs() < 0.5);
    assert!(!c.add(Placed { kind: Kind::Lock, size: Size::Small }) && c.wink.is_some(), "it is there and says so");
    let mut n = 0;
    for a in tiles::ALL {
        for size in [Size::Square, Size::Wide, Size::Small] {
            n += usize::from(a.sizes.contains(&size) && !c.layout.has(a.kind) && c.add(Placed { kind: a.kind, size }));
        }
    }
    run(&mut c, 1.0);
    let w = c.window();
    assert!(n > 4 && c.tiles.iter().all(|t| t.goal().bottom() < w.bottom() - 20.0) && c.more.bottom() < w.bottom(), "{n}");
    assert_eq!(c.tiles.len(), c.layout.0.iter().filter(|p| Center::is_seen(&c.state, p.kind)).count(), "all of them can be seen");
}

#[test]
fn a_tile_gets_another_size_from_its_menu() {
    let mut c = editing();
    let r = rect(&c, Kind::Sound);
    let tile = c.tile_at(r.cx(), r.cy()).unwrap();
    assert_eq!((tile.kind, tile.size, tile.kind.about().sizes.len()), (Kind::Sound, Size::Long, 3));
    assert!(c.resize(Kind::Sound, Size::Wide) && !c.resize(Kind::Sound, Size::Wide));
    run(&mut c, 0.05);
    let half = rect(&c, Kind::Sound).w;
    assert!(half < r.w && half > span(2), "it shrinks: {half}");
    run(&mut c, 1.0);
    assert_eq!(rect(&c, Kind::Sound).w, span(2));
    c.set_editing(false);
    assert_eq!(c.tile_at(r.cx(), r.cy()), None);
}

#[test]
fn the_tiles_are_where_they_react() {
    let (c, k) = (center(), 1.5);
    let w = c.window();
    let mut canvas = Canvas::new((w.w * k).ceil() as i32, (w.h * k).ceil() as i32);
    let panes = Panes::new(&Backdrop::flat([200, 90, 30]), (w.x * k, w.y * k));
    // Twice: the second picture comes from what was kept of the first one.
    for _ in 0..2 {
        c.paint(&mut canvas, &mut Text::new(), &panes, k);
        for t in &c.tiles {
            let at = |x: f32, y: f32| canvas.px[(((y - w.y) * k) as i32 * canvas.w + ((x - w.x) * k) as i32) as usize][3];
            assert_eq!(at(t.goal().cx(), t.goal().y + 4.0), 255, "{:?}", t.kind);
            assert!(at(t.goal().x - GAP * 0.5, t.goal().y - GAP * 0.5) < 90, "{:?}", t.kind);
        }
    }
}

#[test]
fn a_click_between_two_tiles_reaches_nobody_else_while_they_are_arranged() {
    let (mut c, k) = (editing(), 1.0);
    let clear = |c: &Center| {
        let w = c.window();
        let mut canvas = Canvas::new((w.w * k).ceil() as i32, (w.h * k).ceil() as i32);
        c.paint(&mut canvas, &mut Text::new(), &Panes::new(&Backdrop::flat([200, 90, 30]), (w.x * k, w.y * k)), k);
        // Between the four last free places, where not even a shadow falls.
        let (x, y) = (c.left() + UNIT + GAP * 0.5, c.top + 7.0 * (UNIT + GAP) - GAP * 0.5);
        canvas.px.get((((y - w.y) * k) as i32 * canvas.w + ((x - w.x) * k) as i32) as usize).is_none_or(|p| p[3] == 0)
    };
    assert!(!clear(&c));
    c.set_editing(false);
    run(&mut c, 1.0);
    assert!(clear(&c));
}

#[test]
fn everything_can_be_drawn_in_every_size_and_state() {
    let (text, k) = (&mut Text::new(), 1.25);
    let panes = |w: Rect| Panes::new(&Backdrop::flat([20, 20, 20]), (w.x * k, w.y * k));
    let full = State {
        battery: Some((0.42, true)),
        saver: true,
        timer: Some(61.0),
        media: Some(Media { title: "Очень длинное название песни".into(), artist: "Певец".into(), playing: true, art: None }),
        networks: Some(Vec::new()),
        gadgets: Some(vec![Gadget { name: "Наушники".into(), sort: Sort::Headphones, ..Gadget::default() }]),
        hidden: true,
        ..state()
    };
    for s in [State::default(), full] {
        for a in tiles::ALL {
            for &size in a.sizes {
                let mut c = Center::new(s.clone(), Layout(vec![Placed { kind: a.kind, size }]), SCREEN);
                c.set_editing(true);
                run(&mut c, 0.1);
                let w = c.window();
                let mut canvas = Canvas::new((w.w * k).ceil() as i32, (w.h * k).ceil() as i32);
                c.paint(&mut canvas, text, &panes(w), k);
                c.set_editing(false);
                c.unfold(a.kind);
                run(&mut c, 0.1);
                c.paint(&mut canvas, text, &panes(w), k);
                c.close();
                c.step(0.05);
                c.paint(&mut canvas, text, &panes(w), k);
            }
        }
    }
}

#[test]
fn tiles_come_to_rest_also_far_out_on_a_large_display() {
    for (width, dt) in [(2560.0, 1.0 / 144.0), (3840.0, 1.0 / 240.0), (5120.0, 1.0 / 60.0)] {
        let mut c = Center::new(state(), Layout::default(), (width, 1440.0));
        c.set_editing(true);
        c.remove(Kind::Wifi);
        c.resize(Kind::Sound, Size::Small);
        assert!((0..1000).any(|_| !c.step(dt)), "{width}");
    }
}

#[test]
fn it_calms_down() {
    let mut c = center();
    let r = rect(&c, Kind::Wifi);
    c.point(r.cx(), r.cy(), false);
    run(&mut c, 1.0);
    assert!(!c.step(0.016), "a resting pointer needs no new picture");
    let mut c = editing();
    run(&mut c, 1.0);
    assert!(!c.step(0.016), "nor do tiles that nobody arranges");
    c.unfold(Kind::Wifi);
    run(&mut c, 2.0);
    assert!(!c.step(0.016));
}

#[test]
fn dropping_on_the_bar_copies_supported_tiles_without_rearranging_the_grid() {
    for kind in [Kind::Wifi, Kind::Sound, Kind::Battery, Kind::Search] {
        let mut c = editing();
        let old = c.layout.clone();
        let target = rect(&c, Kind::Dark);
        if let Some(r) = c.tile_rect(kind) {
            c.press(r.cx(), r.cy());
        } else {
            c.take_new(Placed { kind, size: Size::Small }, Rect::new(300.0, 330.0, 63.0, 63.0), (325.0, 350.0));
        }
        c.point(target.cx(), target.cy(), true);
        c.point(780.0, 5.0, true);
        assert_eq!(c.bar_target(780.0, 5.0), Some(kind));
        assert_eq!(c.bar_target(780.0, -1.0), None);
        assert_eq!(c.bar_target(-12.0, 12.0), None);
        assert_eq!(c.bar_target(780.0, BAR + 2.0), None);
        assert_eq!(c.release(780.0, 5.0), Some(Act::PinToBar(kind)));
        assert_eq!(c.layout, old);
        assert_eq!(c.point(780.0, 5.0, false), None);
    }
    let mut c = editing();
    let r = rect(&c, Kind::Dark);
    c.press(r.cx(), r.cy());
    c.point(780.0, 5.0, true);
    assert_eq!(c.bar_target(780.0, 5.0), None);
    assert_eq!(c.let_go(true), None);
}
