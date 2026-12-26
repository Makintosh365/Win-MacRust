//! Whether the window looks as measured, and whether it does what is expected of it.

use std::path::PathBuf;
use std::sync::Arc;

use super::entry::tests::entry;
use super::input::{Spot, Tool};
use super::*;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::{Backdrop, Pane};
use crate::gfx::text::Text;

const HOME: &str = "C:\\Users\\А";

fn at(path: &str) -> PathBuf {
    // `join` keeps the tests independent of how the system writes its paths.
    path.split('/').fold(PathBuf::from(HOME), |p, s| if s.is_empty() { p } else { p.join(s) })
}

fn rows(folder: &Path, names: &[&str]) -> List {
    List::Ready(Arc::new(names.iter().enumerate().map(|(i, n)| Arc::new(entry(&folder.to_string_lossy(), n, 1000 * i as u64 + 28))).collect()))
}

/// A little tree of folders that answers whatever the finder wants to know.
fn answer(f: &mut Finder) -> Vec<Act> {
    let mut rest = Vec::new();
    loop {
        let acts = f.take_acts();
        if acts.is_empty() {
            return rest;
        }
        for a in acts {
            if let Act::Watch(all) = &a {
                for p in all {
                    let names: &[&str] = match p.strip_prefix(HOME).map(|p| p.to_string_lossy().into_owned()).as_deref() {
                        Ok("") => &["Документы", "Загрузки", "Музыка", "заметка.txt"],
                        Ok("Документы") => &["Отчёты", "договор.docx", "письмо.txt", "план.txt"],
                        Ok("Документы/Отчёты" | "Документы\\Отчёты") => &["май.txt", "июнь.txt"],
                        _ => &[],
                    };
                    f.listed(p, rows(p, names));
                }
            }
            rest.push(a);
        }
    }
}

fn places() -> Vec<Place> {
    let place = |name: &str, sign, location| Place { path: at(name), label: if name.is_empty() { "А".into() } else { name.into() }, sign, location };
    vec![place("Документы", Sign::Document, false), place("Загрузки", Sign::Download, false), place("Музыка", Sign::Music, false), place("", Sign::Home, true), Place { path: TRASH.into(), label: "Корзина".into(), sign: Sign::Trash, location: true }]
}

fn finder(view: View, size: (f32, f32), side: f32) -> Finder {
    let mut f = Finder::new(&at(""), Prefs { view, size, side, ..Prefs::default() });
    f.set_places(places());
    answer(&mut f);
    f
}

fn click(f: &mut Finder, r: Rect, clicks: u8, mods: Mods) {
    let m = Mouse { x: r.cx(), y: r.cy(), clicks, mods };
    f.press(m);
    f.release(m);
    answer(f);
}

fn pick(f: &mut Finder, column: usize, name: &str, mods: Mods) {
    let r = cell(f, column, name);
    click(f, r, 1, mods);
}

fn cell(f: &Finder, column: usize, name: &str) -> Rect {
    let i = (0..).find(|i| f.entry(column, *i).expect("there is such a file").name == name).unwrap();
    f.cell(column, i)
}

fn near(a: f32, b: f32, by: f32) {
    assert!((a - b).abs() <= by, "{a} and not {b}");
}

// ---- the look

#[test]
fn the_buttons_are_where_the_mac_has_them() {
    // Frame 102, a window of 849 points: left ends and widths of the capsules, from the left end of the window.
    let f = finder(View::Icons, (849.0, 435.0), 147.0);
    let of = |t: Tool| f.tools().into_iter().find(|x| x.0 == t).unwrap().1;
    let seen = [(Tool::Back, 164.0, 36.0), (Tool::Views, 545.0, 47.5), (Tool::Sort, 609.5, 48.5), (Tool::NewFolder, 677.0, 36.3), (Tool::Search, 805.0, 36.0)];
    for (tool, x, w) in seen {
        near(of(tool).x, x, 4.0);
        near(of(tool).w, w, 1.0);
        near(of(tool).y, 8.0, 0.5);
    }
    // Frame 250: the three buttons of the window.
    for (i, x) in [25.5, 48.5, 71.5].into_iter().enumerate() {
        near(f.light_rect(i).cx(), x, 0.5);
        near(f.light_rect(i).cy(), 26.0, 0.5);
    }
    // Frame 92: with 871 points there is room for all views, 36 points each.
    let wide = finder(View::Icons, (874.0, 435.0), 147.0);
    near(wide.tools().into_iter().find(|x| x.0 == Tool::Show(View::List)).unwrap().1.w, 36.0, 0.5);
}

#[test]
fn a_narrow_window_folds_three_buttons_into_one() {
    // Scene 149: at a right edge of 1811 there are three, at 1399 there is one, and it takes a fifth of a second.
    let mut f = finder(View::Icons, (849.0, 435.0), 147.0);
    let one = |f: &Finder| f.tools().iter().any(|t| t.0 == Tool::Rest);
    assert!(!one(&f));
    f.set_size(643.0, 435.0);
    f.step(0.08);
    assert!(!one(&f));
    f.step(0.13);
    assert!(one(&f) && f.tools().iter().find(|t| t.0 == Tool::Rest).unwrap().1.w == BUTTON);
    f.set_size(840.0, 435.0);
    f.step(0.21);
    assert!(!one(&f));
}

#[test]
fn the_sidebar_has_the_steps_of_the_mac() {
    // Frame 102: rows 32 points apart, a heading 39.5 after the last row and 24.5 before the next.
    let f = finder(View::Icons, (849.0, 435.0), 147.0);
    let rows = [0, 1, 2, 3].map(|i| f.place_rect(i));
    let heading = rows[3].cy() - HEADING_BEFORE;
    near(rows[1].cy() - rows[0].cy(), 32.0, 0.01);
    near(heading - rows[2].cy(), 39.5, 0.01);
    near(rows[3].cy() - heading, 24.5, 0.01);
    // The plate of the chosen one, from 148 to 404 pixels with the window at 113.
    near(rows[3].x, 17.5, 1.0);
    near(rows[3].w, 128.0, 1.5);
}

#[test]
fn the_grid_has_the_steps_of_the_mac() {
    // Frame 102: middles of the first icon and of its name, the next ones 112 points further.
    let f = finder(View::Icons, (849.0, 435.0), 147.0);
    let r = f.cell(0, 0);
    near(r.cx(), 221.0, 1.0);
    near(f.metrics().icon(r).cy(), 97.5, 1.0);
    near(f.metrics().label(r).y + 10.0, 144.0, 1.0);
    near(f.cell(0, 1).x - r.x, 112.0, 0.01);
    assert_eq!(f.per_row(), 6, "six in a row, as on the frame");
}

#[test]
fn the_list_has_the_steps_of_the_mac() {
    // Frame 250: a window of 961 points with a sidebar of 122.5.
    let f = finder(View::List, (961.0, 689.0), 122.5);
    let first = f.cell(0, 0);
    near(first.cy(), 95.5, 0.6);
    near(f.cell(0, 1).y - first.y, 20.0, 0.01);
    near(first.x, 140.5, 0.6);
    near(first.right(), 951.5, 0.6);
    let heads = f.head_rects();
    assert_eq!(heads.iter().map(|h| h.0).collect::<Vec<_>>(), [Sort::Name, Sort::Changed, Sort::Size, Sort::Kind]);
    for ((_, r), x) in heads[1..].iter().zip([552.0, 733.0, 830.0]) {
        near(r.x, x, 1.0);
    }
    near(heads[0].1.bottom(), 80.0, 0.5);
    // The path and the line below it: their middles are 41 and 13 points above the lower end.
    let end = f.body().bottom();
    near(689.0 - (end + PATH_BAR * 0.5), 41.0, 0.6);
    near(689.0 - (end + PATH_BAR + STATUS_BAR * 0.5), 13.0, 0.6);
}

#[test]
fn the_corners_have_the_outline_of_the_mac() {
    // Frame 102: how far the left end of the window is from its straight side, at a height in pixels from the top.
    let seen = [(4.5, 29.0), (8.5, 21.0), (12.5, 16.0), (16.5, 13.0), (20.5, 9.0), (24.5, 7.0), (32.5, 4.0), (40.5, 2.0)];
    let s = crate::gfx::canvas::Shape::new(Rect::new(0.0, 0.0, 1698.0, 870.0), RADIUS * 2.0);
    for (y, x) in seen {
        let own = (0..200).map(|i| i as f32 * 0.25).find(|x| s.at(*x, y).0 < 0.0).unwrap();
        near(own, x, 2.2);
    }
}

#[test]
fn the_glass_takes_the_colours_of_the_mac() {
    // What was behind the sidebar and what it looked like there, as RGB: frame 250 over black, frame 92 over purple,
    // frame 2703 over a light window.
    let seen = [(true, [0, 0, 0], [16, 16, 16]), (true, [79, 55, 135], [38, 29, 61]), (false, [250, 250, 250], [246, 247, 248])];
    for (dark, [r, g, b], looks) in seen {
        let pane = Pane::new(glass(dark), &Backdrop::flat([b, g, r]));
        let mut c = Canvas::new(120, 120);
        crate::gfx::glass::plate(&mut c, Rect::new(0.0, 0.0, 120.0, 120.0), 10.0, &pane, (0.0, 0.0), 1.0);
        let p = c.px[60 * 120 + 60];
        for (own, want) in [p[2], p[1], p[0]].into_iter().zip(looks) {
            assert!(own.abs_diff(want) <= 9, "{p:?} over {r} {g} {b}, seen {looks:?}");
        }
    }
}

fn picture(f: &mut Finder, k: f32) -> (Vec<[u8; 4]>, i32, i32) {
    let (w, h) = ((f.size().0 * k) as i32, (f.size().1 * k) as i32);
    let mut px = vec![[0; 4]; (w * h) as usize];
    let pane = Pane::new(glass(f.dark), &Backdrop::flat([90, 90, 90]));
    let mut text = Text::new();
    // The second time the icons are there.
    for _ in 0..2 {
        f.paint(&mut Surface::new(&mut px, w, h), &mut text, &pane, (0.0, 0.0), k);
        for a in f.take_acts() {
            if let Act::Icons(all) = a {
                all.into_iter().for_each(|i| f.picture(i, Arc::new(Bitmap::new(64, 64, vec![[200, 120, 40, 255]; 4096]))));
            }
        }
    }
    (px, w, h)
}

#[test]
fn the_window_is_solid_inside_and_clear_at_its_corners() {
    for view in [View::Icons, View::List, View::Columns, View::Gallery] {
        for k in [1.0, 1.5, 2.0] {
            let mut f = finder(view, (700.0, 400.0), 146.0);
            let (px, w, h) = picture(&mut f, k);
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert_eq!(px[(y * w + x) as usize], [0; 4], "{view:?} {k}: corner {x} {y}");
            }
            let hole = (0..w * h).find(|i| px[*i as usize][3] != 255 && (i % w).min(w - 1 - i % w) > (31.0 * k) as i32);
            assert_eq!(hole, None, "{view:?} {k}");
            assert!(px.iter().all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "colours stay premultiplied");
        }
    }
}

#[test]
fn computer_bars_show_used_space_and_only_the_hovered_card_needs_a_redraw() {
    for dark in [false, true] {
        for k in [1.0, 1.25, 1.5, 2.0] {
            let mut f = Finder::new(Path::new(COMPUTER), Prefs::default());
            f.set_dark(dark);
            f.set_drives(Arc::from([
                Drive::new('C', DriveKind::Local, "Основной диск Windows с очень длинным именем", "NTFS", Space::measured(75, 100)),
                Drive::new('D', DriveKind::Local, "Архив", "NTFS", Space::measured(10, 100)),
                Drive::new('F', DriveKind::Optical, "", "", Space::Empty),
            ]));
            let (mut px, w, h) = picture(&mut f, k);
            let cards = f.cards();
            let at = |i, part: f32| {
                let r = cards.card(i);
                let x = r.x + 16.0 + part * (r.w - 32.0);
                let y = r.y + 69.0;
                px[((y * k) as i32 * w + (x * k) as i32) as usize]
            };
            let blue = at(0, 0.21);
            let red = at(1, 0.86);
            assert!(blue[0] > blue[2] + 70 && red[2] > red[0] + 70);
            assert_eq!(at(0, 0.29), at(1, 0.94), "free portion has no colour");
            assert!(at(2, 0.2)[0].abs_diff(at(2, 0.2)[2]) < 4, "no bar for missing media");
            let first = cards.card(0);
            let (mut text, pane) = (Text::new(), Pane::new(glass(dark), &Backdrop::flat([90, 90, 90])));
            let mut paint = |f: &mut Finder, px: &mut Vec<[u8; 4]>| f.paint(&mut Surface::new(px, w, h), &mut text, &pane, (0.0, 0.0), k);
            assert_eq!(paint(&mut f, &mut px), None);
            f.pointer_moved(first.cx(), first.cy());
            let (l, t, r, b) = paint(&mut f, &mut px).unwrap();
            assert!(r - l < w / 2 && b - t < h / 3, "hovering does not repaint the window");
            let mut whole = vec![[0; 4]; px.len()];
            f.refresh();
            paint(&mut f, &mut whole);
            assert!(px == whole, "partial and full draw disagree for {k} / {dark}");
        }
    }
}

#[test]
fn drawing_a_part_again_changes_nothing_else() {
    let mut f = finder(View::Columns, (820.0, 420.0), 146.0);
    pick(&mut f, 0, "Документы", Mods::default());
    (0..400).for_each(|_| {
        f.step(0.01);
    });
    let (mut px, w, h) = picture(&mut f, 1.5);
    let before = px.clone();
    let (mut text, pane) = (Text::new(), Pane::new(glass(false), &Backdrop::flat([90, 90, 90])));
    let mut draw = |f: &mut Finder, px: &mut Vec<[u8; 4]>| f.paint(&mut Surface::new(px, w, h), &mut text, &pane, (0.0, 0.0), 1.5);
    assert_eq!(draw(&mut f, &mut px), None, "nothing has changed");
    for d in [Dirty { side: true, ..Dirty::default() }, Dirty { main: true, ..Dirty::default() }, Dirty { all: true, ..Dirty::default() }] {
        f.dirty = d;
        assert!(draw(&mut f, &mut px).is_some());
        assert!(px == before);
    }
}

#[test]
fn glass_that_is_kept_looks_like_new_glass() {
    let (w, h) = (300usize, 700usize);
    let paper: Vec<[u8; 4]> = (0..w * h).map(|i| [(i % w) as u8, (i / w / 3) as u8, 90, 255]).collect();
    let pane = Pane::new(glass(true), &Backdrop::new(w, h, &paper, 9.0));
    let mut text = Text::new();
    let mut draw = |f: &mut Finder| {
        let (w, h) = (f.size().0 as i32, f.size().1 as i32);
        let mut px = vec![[0; 4]; (w * h) as usize];
        f.paint(&mut Surface::new(&mut px, w, h), &mut text, &pane, (0.0, 0.0), 1.0);
        px
    };
    let mut pulled = finder(View::List, (600.0, 420.0), 146.0);
    draw(&mut pulled);
    for h in [560.0, 380.0, 470.0] {
        pulled.set_size(600.0, h);
        let (kept, new) = (draw(&mut pulled), draw(&mut finder(View::List, (600.0, h), 146.0)));
        let off = kept.iter().zip(&new).flat_map(|(a, b)| (0..4).map(|i| a[i].abs_diff(b[i]))).max().unwrap();
        assert!(off <= 1, "{h}: {off}");
    }
}

#[test]
fn a_scrolled_folder_is_drawn_alone_and_looks_the_same() {
    let long: Vec<String> = (0..200).map(|i| format!("файл {i}.txt")).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let pane = Pane::new(glass(true), &Backdrop::flat([90, 40, 90]));
    let mut text = Text::new();
    for view in [View::Icons, View::List, View::Columns, View::Gallery] {
        let mut f = finder(view, (820.0, 420.0), 146.0);
        f.listed(&at(""), rows(&at(""), &long));
        let (mut px, w, h) = picture(&mut f, 1.5);
        let mut draw = |f: &mut Finder, px: &mut Vec<[u8; 4]>| f.paint(&mut Surface::new(px, w, h), &mut text, &pane, (0.0, 0.0), 1.5);
        f.refresh();
        draw(&mut f, &mut px);
        f.wheel(200.0, 200.0, 0.0, 2.0);
        for _ in 0..6 {
            f.step(0.03);
            let (x0, y0, x1, y1) = draw(&mut f, &mut px).expect("it has moved");
            assert_eq!(x1 - x0 < w / 2, view == View::Columns, "only the one column");
            assert_eq!(y0 > 0, view == View::Gallery, "the preview has not moved");
            if view == View::Gallery {
                assert!(y1 - y0 <= (STRIP * 1.5).ceil() as i32);
            }
        }
        let alone = px.clone();
        f.refresh();
        draw(&mut f, &mut px);
        assert!(px == alone, "{view:?}");
    }
}

#[test]
fn the_shadow_fits_any_window() {
    let s = Shade::new(1.0, true);
    for (w, h) in [(700, 420), (480, 300), (1500, 900)] {
        let m = s.margin;
        let (mut quick, mut exact) = (Canvas::new(w + 2 * m, h + 2 * m), Canvas::new(w + 2 * m, h + 2 * m));
        let (w2, h2) = (quick.w, quick.h);
        s.paint(&mut Surface::new(&mut quick.px, w2, h2));
        exact.shadow(Rect::new(m as f32, m as f32, w as f32, h as f32), RADIUS, paint::SHADOW.0, paint::SHADOW.1, paint::SHADOW.2);
        let off = quick.px.iter().zip(&exact.px).map(|(a, b)| a[3].abs_diff(b[3])).max().unwrap();
        assert!(off <= 3, "{w}x{h}: {off}");
    }
}

#[test]
fn only_the_moving_edges_of_the_shadow_need_paint_even_with_padded_rows() {
    let empty = [73, 15, 44, 99];
    for active in [true, false] {
        let s = Shade::new(1.25, active);
        let stride = 958;
        let mut px = vec![empty; stride * 685];
        let mut old = None;
        for (w, h) in [(823, 604), (932, 604), (927, 484), (927, 531), (78, 70), (71, 65), (128, 65), (1, 23), (233, 1), (471, 378), (919, 678)] {
            let before = px.clone();
            s.repaint(&mut Surface { px: &mut px, w, h, stride: stride as i32 }, old);
            let mut reference = Canvas::new(w, h);
            reference.px.fill(empty);
            s.paint(&mut Surface::new(&mut reference.px, w, h));
            for (y, (a, b)) in px.chunks_exact(stride).zip(before.chunks_exact(stride)).enumerate() {
                let split = if y < h as usize { w as usize } else { 0 };
                if split > 0 {
                    assert!(a[..split] == *reference.row(y as i32), "{old:?} -> {w}x{h} at {y}");
                }
                assert!(a[split..] == b[split..]);
            }
            old = Some((w, h));
        }
    }
}

#[test]
fn a_large_shadow_is_the_same_in_bands_and_in_one_pass_and_spares_the_padding() {
    let (w, h, stride) = (2113, 1137, 2176);
    let len = (stride * h) as usize;
    let untouched = [23, 17, 55, 69];
    for active in [true, false] {
        let s = Shade::new(1.75, active);
        let mut pixels = vec![untouched; len + 11];
        let mut reference = pixels.clone();
        s.repaint(&mut Surface { px: &mut reference, w, h, stride }, Some((0, 0)));
        s.paint(&mut Surface { px: &mut pixels, w, h, stride });
        assert!(pixels == reference);
        for row in pixels[..len].chunks_exact(stride as usize) {
            assert!(row[w as usize..].iter().all(|p| *p == untouched));
        }
        assert_eq!(&pixels[len..], &[untouched; 11]);
        // A caller can lend us exactly up to the final pixel with no extra row padding.
        let end = len - (stride - w) as usize;
        pixels.fill(untouched);
        s.paint(&mut Surface { px: &mut pixels[..end], w, h, stride });
        assert!(pixels == reference);
    }
}

#[test]
fn the_shadow_falls_off_like_the_macs() {
    // Frame 2703, 1.13 pixels to a point: how much darker a white ground is, to the right of the window.
    let s = Shade::new(1.0, true);
    let mut c = Canvas::new(900 + 2 * s.margin, 600 + 2 * s.margin);
    let (w, h) = (c.w, c.h);
    s.paint(&mut Surface::new(&mut c.px, w, h));
    for (px, dark) in [(5.0, 0.194), (13.0, 0.146), (21.0, 0.09), (29.0, 0.06), (37.0, 0.036), (45.0, 0.024), (57.0, 0.012)] {
        let x = s.margin + 900 + (px / 1.13) as i32;
        near(c.px[((s.margin + 300) * c.w + x) as usize][3] as f32 / 255.0, dark, 0.045);
    }
}

#[test]
fn a_new_row_pushes_the_others_down_as_on_the_recording() {
    // Scene 78: height of the new row in pixels of 40, a thirtieth of a second apart.
    let mut r = Ramp::at(0.0);
    r.step(true, GROW, 0.0);
    for (i, high) in [2.0, 10.0, 28.0, 40.0].into_iter().enumerate() {
        // The first frame shows the row a little after it began.
        r.step(true, GROW, if i == 0 { 0.022 } else { 1.0 / 30.0 });
        near(r.value(), high / 40.0, 0.12);
    }
}

// ---- what it does

#[test]
fn a_folder_opens_in_the_next_column() {
    let mut f = finder(View::Columns, (1200.0, 500.0), 146.0);
    pick(&mut f, 0, "Документы", Mods::default());
    assert_eq!((f.columns.len(), f.title().as_str()), (2, "Документы"));
    pick(&mut f, 1, "Отчёты", Mods::default());
    assert_eq!((f.columns.len(), f.at), (3, 1));
    // Something else in the first column: what stood to the right of it goes.
    pick(&mut f, 0, "заметка.txt", Mods::default());
    assert_eq!((f.columns.len(), f.preview_rect().is_some()), (1, true));
    f.back();
    answer(&mut f);
    assert_eq!(f.folder(), at("Документы/Отчёты"));
    f.back();
    assert_eq!((f.folder(), f.columns.len()), (at("Документы").as_path(), 2));
    f.forward();
    assert_eq!(f.columns.len(), 3);
}

#[test]
fn the_arrow_keys_walk_through_columns() {
    let mut f = finder(View::Columns, (1200.0, 500.0), 146.0);
    let press = |f: &mut Finder, k: Key| {
        f.key(k, Mods::default());
        answer(f);
    };
    press(&mut f, Key::Down);
    assert_eq!(f.chosen()[0].name, "Документы");
    press(&mut f, Key::Right);
    assert_eq!((f.at, f.chosen()[0].name.as_str(), f.columns.len()), (1, "Отчёты", 3));
    press(&mut f, Key::Right);
    press(&mut f, Key::End);
    assert_eq!((f.at, f.chosen()[0].name.as_str()), (2, "июнь.txt"));
    press(&mut f, Key::Left);
    press(&mut f, Key::Left);
    assert_eq!((f.at, f.chosen()[0].name.as_str()), (0, "Документы"));
    press(&mut f, Key::Left);
    assert_eq!(f.at, 0, "there is nothing further to the left");
}

#[test]
fn a_range_and_single_ones_can_be_chosen() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let (shift, ctrl) = (Mods { shift: true, ..Mods::default() }, Mods { ctrl: true, ..Mods::default() });
    let names = |f: &Finder| f.chosen().iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    pick(&mut f, 0, "заметка.txt", Mods::default());
    pick(&mut f, 0, "Загрузки", shift);
    assert_eq!(names(&f), ["Загрузки", "Музыка", "заметка.txt"]);
    pick(&mut f, 0, "Музыка", ctrl);
    assert_eq!(names(&f), ["Загрузки", "заметка.txt"]);
    // A click on one of several, without anything held, leaves only that one.
    pick(&mut f, 0, "Загрузки", Mods::default());
    assert_eq!(names(&f), ["Загрузки"]);
    f.key(Key::Char('a'), ctrl);
    assert_eq!(f.chosen().len(), 4);
    f.key(Key::Down, shift);
    assert!(f.status().starts_with("Выбрано"));
}

#[test]
fn a_frame_chooses_what_it_touches() {
    let mut f = finder(View::Icons, (849.0, 500.0), 146.0);
    let r = f.cell(0, 0);
    f.press(Mouse { x: r.x + 60.0, y: r.y + 330.0, clicks: 1, mods: Mods::default() });
    f.pointer_moved(r.x + 180.0, r.y + 40.0);
    assert_eq!(f.chosen().len(), 2);
    f.pointer_moved(r.x + 80.0, r.y + 40.0);
    assert_eq!(f.chosen().len(), 1, "it can also become smaller");
}

#[test]
fn a_double_click_opens() {
    let mut f = finder(View::Icons, (849.0, 500.0), 146.0);
    let icon = |f: &Finder, n: &str| {
        let r = cell(f, 0, n);
        Rect::new(r.cx() - 10.0, r.y + 30.0, 20.0, 20.0)
    };
    let r = icon(&f, "заметка.txt");
    f.press(Mouse { x: r.cx(), y: r.cy(), clicks: 2, mods: Mods::default() });
    assert!(answer(&mut f).is_empty(), "nothing is chosen yet, so nothing opens");
    click(&mut f, r, 1, Mods::default());
    f.press(Mouse { x: r.cx(), y: r.cy(), clicks: 2, mods: Mods::default() });
    assert!(answer(&mut f).contains(&Act::Open(vec![at("заметка.txt")])));
    let r = icon(&f, "Документы");
    click(&mut f, r, 1, Mods::default());
    click(&mut f, r, 2, Mods::default());
    assert_eq!(f.folder(), at("Документы"));
    f.up();
    answer(&mut f);
    assert_eq!((f.folder(), f.chosen()[0].name.as_str()), (at("").as_path(), "Документы"));
}

#[test]
fn the_up_command_stops_at_a_cached_parent_column_and_then_reaches_computer() {
    let path = Path::new("C:\\");
    let child = path.join("Документы");
    let mut f = Finder::new(path, Prefs::default());
    f.listed(path, rows(path, &["Документы"]));
    f.key(Key::Down, Mods::default());
    f.listed(&child, rows(&child, &["первый.txt"]));
    assert_eq!(f.folder(), child);
    f.run(Command::Up);
    assert_eq!(f.folder(), path);
    assert_eq!(f.chosen()[0].path, child);
    f.run(Command::Open);
    assert_eq!(f.folder(), child);
    f.run(Command::Up);
    f.key(Key::Up, Mods { alt: true, ..Mods::default() });
    assert!(f.on_computer());
    f.back();
    assert_eq!(f.folder(), path);
    f.back();
    assert_eq!(f.folder(), child);
}

#[test]
fn a_name_is_changed_in_its_place() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    pick(&mut f, 0, "заметка.txt", Mods::default());
    f.key(Key::Enter, Mods::default());
    assert_eq!(f.rename.as_ref().unwrap().field.parts().1, "заметка");
    "итоги".chars().for_each(|c| f.letter(c));
    f.key(Key::Enter, Mods::default());
    assert_eq!(answer(&mut f), [Act::Do(Job::Rename { path: at("заметка.txt"), name: "итоги.txt".into() })]);
    // The same name, or none, is no change; Escape is none either.
    for keys in [vec![Key::Enter], vec![Key::Delete, Key::Enter], vec![Key::Backspace, Key::Escape]] {
        f.key(Key::F2, Mods::default());
        let all = Mods { ctrl: true, ..Mods::default() };
        if keys[0] == Key::Delete {
            f.key(Key::Char('a'), all);
        }
        keys.into_iter().for_each(|k| {
            f.key(k, Mods::default());
        });
        assert!(answer(&mut f).is_empty() && f.rename.is_none());
    }
    // A second, slow click on the name does the same as the key.
    let r = cell(&f, 0, "заметка.txt");
    click(&mut f, Rect::new(r.x + 60.0, r.y, 10.0, r.h), 1, Mods::default());
    assert!(f.rename.is_none());
    (0..80).for_each(|_| {
        f.step(0.01);
    });
    assert!(f.rename.is_some());
}

#[test]
fn a_new_folder_gets_its_name_at_once() {
    let mut f = finder(View::Columns, (1000.0, 500.0), 146.0);
    f.run(Command::NewFolder);
    assert_eq!(answer(&mut f), [Act::Do(Job::NewFolder { into: at(""), name: "Новая папка".into(), with: vec![] })]);
    f.listed(&at(""), rows(&at(""), &["Документы", "Новая папка", "заметка.txt"]));
    f.finished(Report { made: vec![at("Новая папка")], name_it: true, trouble: None });
    assert_eq!((f.rename.as_ref().unwrap().field.parts().1.as_str(), f.chosen()[0].name.as_str()), ("Новая папка", "Новая папка"));
}

#[test]
fn files_are_only_ever_put_into_the_bin() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    pick(&mut f, 0, "заметка.txt", Mods::default());
    let want = [Act::Do(Job::Trash(vec![at("заметка.txt")]))];
    for (key, mods) in [(Key::Delete, Mods::default()), (Key::Delete, Mods { shift: true, ..Mods::default() }), (Key::Backspace, Mods { ctrl: true, ..Mods::default() })] {
        f.key(key, mods);
        assert_eq!(answer(&mut f), want, "{key:?} {mods:?}");
    }
}

#[test]
fn what_is_carried_goes_into_the_folder_under_it() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let (file, folder) = (cell(&f, 0, "заметка.txt"), cell(&f, 0, "Музыка"));
    let carry = |f: &mut Finder, to: (f32, f32), mods: Mods| {
        f.press(Mouse { x: file.cx(), y: file.cy(), clicks: 1, mods: Mods::default() });
        f.pointer_moved(file.cx() + 2.0, file.cy());
        assert!(f.carrying().is_none(), "a shaky click carries nothing");
        f.pointer_moved(to.0, to.1);
        assert_eq!(f.carrying(), Some(1));
        f.release(Mouse { x: to.0, y: to.1, clicks: 1, mods });
        answer(f).into_iter().filter(|a| matches!(a, Act::Do(_))).collect::<Vec<_>>()
    };
    let (files, into) = (vec![at("заметка.txt")], at("Музыка"));
    let over = (folder.cx(), folder.cy());
    assert_eq!(carry(&mut f, over, Mods::default()), [Act::Do(Job::Move { files: files.clone(), into: into.clone() })]);
    assert_eq!(carry(&mut f, over, Mods { ctrl: true, ..Mods::default() }), [Act::Do(Job::Copy { files: files.clone(), into })]);
    // To where it is already: nothing happens.
    assert!(carry(&mut f, (file.cx(), file.bottom() + 60.0), Mods::default()).is_empty());
    let bin = f.place_rect(4);
    assert_eq!(carry(&mut f, (bin.cx(), bin.cy()), Mods::default()), [Act::Do(Job::Trash(files))]);
}

#[test]
fn a_folder_cannot_be_put_into_itself() {
    let mut f = finder(View::Columns, (1200.0, 500.0), 146.0);
    pick(&mut f, 0, "Документы", Mods::default());
    let (from, inside) = (cell(&f, 0, "Документы"), cell(&f, 1, "Отчёты"));
    f.press(Mouse { x: from.cx(), y: from.cy(), clicks: 1, mods: Mods::default() });
    f.pointer_moved(inside.cx(), inside.cy());
    assert!(f.carrying().is_some() && f.takes().is_none());
}

#[test]
fn a_folder_opens_under_what_is_held_over_it() {
    let mut f = finder(View::Icons, (849.0, 500.0), 146.0);
    let r = cell(&f, 0, "Документы");
    f.carried_over(&[PathBuf::from("D:\\фото.png")], r.cx(), r.y + 40.0, false);
    assert_eq!(f.takes(), Some(at("Документы").as_path()));
    // Scene 158: the lid is open after a third of a second.
    f.step(0.17);
    near(f.lid.as_ref().unwrap().1.value(), 0.5, 0.08);
    f.step(0.17);
    assert_eq!(f.lid.as_ref().unwrap().1.value(), 1.0);
    (0..70).for_each(|_| {
        f.step(0.01);
    });
    answer(&mut f);
    assert_eq!(f.folder(), at("Документы"), "and in the end it goes in");
    // From another disk things are copied.
    let r = cell(&f, 1, "договор.docx");
    f.carried_over(&[PathBuf::from("D:\\фото.png")], r.cx(), r.y + 40.0, false);
    f.put_down(Mods::default());
    if cfg!(windows) {
        assert_eq!(answer(&mut f).last(), Some(&Act::Do(Job::Copy { files: vec!["D:\\фото.png".into()], into: at("Документы") })));
    }
}

#[test]
fn the_search_looks_here_first_and_then_deeper() {
    let mut f = finder(View::Columns, (1000.0, 500.0), 146.0);
    f.key(Key::Char('f'), Mods { ctrl: true, ..Mods::default() });
    "зам".chars().for_each(|c| f.letter(c));
    assert_eq!((f.shape(), f.rows.len()), (View::List, 1));
    assert_eq!(answer(&mut f).last(), Some(&Act::Search(Some((at(""), "зам".into())))));
    f.found("за".into(), Arc::new(vec![]));
    assert_eq!(f.rows.len(), 1, "an answer to an older question is not used");
    f.found("зам".into(), Arc::new(vec![Arc::new(entry(HOME, "заметка.txt", 1)), Arc::new(entry(HOME, "замок.png", 2))]));
    assert_eq!(f.rows.len(), 2);
    f.key(Key::Down, Mods::default());
    assert_eq!(f.chosen()[0].name, "заметка.txt");
    f.key(Key::Escape, Mods::default());
    assert_eq!((f.shape(), f.search.open), (View::Columns, false));
    let done = answer(&mut f);
    assert_eq!(done.last(), Some(&Act::Search(None)));
    assert!(done.contains(&Act::Preview(at("заметка.txt"))));
}

#[test]
fn an_invisible_preview_does_not_read_files_and_quick_look_still_works() {
    for view in [View::List, View::Icons, View::Columns] {
        let mut f = finder(view, (900.0, 500.0), 146.0);
        f.run(Command::Preview);
        f.key(Key::End, Mods::default());
        let file = at("заметка.txt");
        assert_eq!(f.chosen()[0].path, file);
        let asked = answer(&mut f);
        assert!(asked.contains(&Act::Programs("txt".into())));
        assert!(!asked.contains(&Act::Preview(file.clone())));
        f.run(Command::Look);
        assert!(answer(&mut f).contains(&Act::Preview(file.clone())));
        f.look_closed();
        f.previewed(Preview { path: file.clone(), ..Default::default() });
        assert!(f.preview().is_none(), "late answer to a closed Quick Look");
        f.run(Command::Preview);
        assert_eq!(answer(&mut f).contains(&Act::Preview(file)), view == View::Columns);
    }
}

#[test]
fn letters_find_a_name() {
    let mut f = finder(View::Icons, (849.0, 500.0), 146.0);
    f.letter('з');
    assert_eq!(f.chosen()[0].name, "Загрузки");
    "аме".chars().for_each(|c| f.letter(c));
    assert_eq!(f.chosen()[0].name, "заметка.txt");
    (0..12).for_each(|_| {
        f.step(0.1);
    });
    f.letter('м');
    assert_eq!(f.chosen()[0].name, "Музыка");
    (0..12).for_each(|_| {
        f.step(0.1);
    });
    answer(&mut f);
    f.letter(' ');
    assert_eq!(answer(&mut f), [Act::Look(true), Act::Preview(at("Музыка"))]);
}

#[test]
fn folders_unfold_in_the_list() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let r = cell(&f, 0, "Документы");
    let twist = Rect::new(r.x + 4.0, r.y, 9.0, r.h);
    assert_eq!(f.spot(twist.cx(), twist.cy()), Spot::Twist(0));
    click(&mut f, twist, 1, Mods::default());
    assert_eq!((f.rows.len(), f.rows[1].depth), (8, 1));
    f.key(Key::Down, Mods::default());
    f.key(Key::Down, Mods::default());
    f.key(Key::Left, Mods::default());
    assert_eq!(f.chosen()[0].name, "Документы", "from inside to the folder itself");
    f.key(Key::Left, Mods::default());
    answer(&mut f);
    assert_eq!(f.rows.len(), 4);
}

#[test]
fn what_is_gone_from_the_disk_is_gone_from_the_window() {
    let mut f = finder(View::Columns, (1200.0, 500.0), 146.0);
    pick(&mut f, 0, "Документы", Mods::default());
    f.listed(&at(""), rows(&at(""), &["Загрузки", "заметка.txt"]));
    answer(&mut f);
    assert_eq!((f.columns.len(), f.chosen().len()), (1, 0));
    f.listed(&at(""), List::Closed("Нет доступа".into()));
    f.key(Key::Down, Mods::default());
    picture(&mut f, 1.0);
}

#[test]
fn everything_that_can_be_pressed_is_inside_the_window() {
    for view in [View::Icons, View::List, View::Columns, View::Gallery] {
        for size in [LEAST, (900.0, 500.0), (1920.0, 1000.0)] {
            let mut f = finder(view, size, 146.0);
            f.new_tab(&at("Музыка"), true);
            rest(&mut f);
            picture(&mut f, 1.0);
            for y in 0..size.1 as i32 / 3 {
                for x in 0..size.0 as i32 / 3 {
                    let (x, y) = (x as f32 * 3.0, y as f32 * 3.0);
                    f.pointer_moved(x, y);
                    f.cursor(x, y);
                }
            }
            for (_, r) in f.tools() {
                assert!(r.x >= 0.0 && r.right() <= size.0, "{view:?} {size:?} {r:?}");
            }
        }
    }
}

#[test]
fn the_order_is_turned_round_by_a_second_click() {
    let mut f = finder(View::List, (961.0, 500.0), 122.5);
    let head = f.head_rects()[2].1;
    click(&mut f, head, 1, Mods::default());
    assert_eq!((f.prefs.order.by, f.prefs.order.back), (Sort::Size, false));
    click(&mut f, head, 1, Mods::default());
    assert!(f.prefs.order.back);
}

#[test]
fn menus_fit_what_is_chosen() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let alive = |items: &[super::super::menu::Item<Command>], c: Command| items.iter().any(|i| i.command == Some(c.clone()));
    assert!(!alive(&menus::file(&f.facts()), Command::Trash) && !alive(&menus::edit(&f.facts()), Command::Copy));
    pick(&mut f, 0, "заметка.txt", Mods::default());
    let file = menus::file(&f.facts());
    assert!(alive(&file, Command::Trash) && alive(&file, Command::OpenWith) && alive(&file, Command::Tab(TabDo::New)));
    assert!(file.iter().any(|i| i.text == "Новая папка из «заметка.txt»"));
    f.choose_all();
    assert!(menus::file(&f.facts()).iter().any(|i| i.text == "Новая папка из (4 объекта)"));
    // The current view and order are marked.
    let view = menus::view(&f.facts());
    assert!(view.iter().any(|i| i.checked && i.command == Some(Command::Show(View::List))));
    assert!(view.iter().any(|i| !i.more.is_empty() && i.more[0].checked));
    assert!(menus::go(&f.facts()).iter().any(|i| i.command == Some(Command::Go(at("Загрузки")))));
    // Nothing in any menu removes files past the bin.
    let all = [menus::file(&f.facts()), menus::edit(&f.facts()), menus::of_file(&f.facts()), menus::of_folder(&f.facts())].concat();
    assert!(all.iter().all(|i| !i.text.to_lowercase().contains("немедленно")));
}

fn tabs(f: &Finder) -> Vec<String> {
    (0..f.tab_count()).map(|i| f.tab_name(i)).collect()
}

/// Lets everything that moves come to rest.
fn rest(f: &mut Finder) {
    (0..200).for_each(|_| {
        f.step(0.01);
    });
    answer(f);
}

const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };

#[test]
fn a_tab_goes_on_where_it_was_left() {
    let mut f = finder(View::Columns, (1200.0, 500.0), 146.0);
    pick(&mut f, 0, "Документы", Mods::default());
    let top = f.body().y;
    f.key(Key::Char('t'), CTRL);
    rest(&mut f);
    assert_eq!((tabs(&f), f.tabs.at), (vec!["Документы".to_string(), "Документы".into()], 1));
    near(f.body().y - top, 36.0, 0.01);
    f.go(&at("Музыка"));
    f.set_view(View::List);
    rest(&mut f);
    assert_eq!(tabs(&f), ["Документы", "Музыка"]);
    // Back to the first: its columns, its view, what is chosen in it and the way back are as they were.
    f.key(Key::Tab, CTRL);
    assert!(f.count() > 0, "what was read before is seen at once");
    assert!(answer(&mut f).iter().any(|a| *a == Act::Watch(vec![at(""), at("Документы")])), "and is read again");
    assert_eq!((f.tabs.at, f.shape(), f.columns.len(), f.chosen()[0].name.as_str()), (0, View::Columns, 2, "Документы"));
    f.back();
    answer(&mut f);
    assert_eq!(f.folder(), at(""));
    f.key(Key::Tab, Mods { shift: true, ..CTRL });
    answer(&mut f);
    assert_eq!((f.tabs.at, f.shape(), f.folder()), (1, View::List, at("Музыка").as_path()));
    // Closing the last tab but one takes the strip away, and closing that the window.
    f.key(Key::Char('w'), CTRL);
    rest(&mut f);
    assert_eq!((f.tab_count(), f.body().y, f.folder()), (1, top, at("").as_path()));
    f.key(Key::Char('w'), CTRL);
    assert_eq!(answer(&mut f), [Act::Close]);
}

#[test]
fn the_strip_is_pressed_and_dragged() {
    let mut f = finder(View::List, (1000.0, 500.0), 146.0);
    for p in ["Документы", "Загрузки", "Музыка"] {
        f.new_tab(&at(p), true);
    }
    rest(&mut f);
    // Those behind stand next to this one, the newest first, and this one stays.
    assert_eq!((tabs(&f), f.tabs.at), (["А", "Музыка", "Загрузки", "Документы"].map(String::from).to_vec(), 0));
    let r = f.tab_rect(2);
    click(&mut f, r, 1, Mods::default());
    assert_eq!((f.tabs.at, f.folder()), (2, at("Загрузки").as_path()));
    rest(&mut f);
    near(f.plate_rect().x, f.tab_rect(2).x, 0.1);
    // Dragged to the left end: the others move up, and their order stays.
    let (from, to) = (f.tab_rect(2), f.tab_rect(0));
    f.press(Mouse { x: from.cx(), y: from.cy(), clicks: 1, mods: Mods::default() });
    f.pointer_moved(from.cx() - 3.0, from.cy());
    assert_eq!(f.tabs.at, 2, "a shaky click moves nothing");
    (0..20).for_each(|i| f.pointer_moved(from.cx() + (to.cx() - from.cx()) * i as f32 / 19.0, from.cy()));
    f.release(Mouse { x: to.cx(), y: to.cy(), clicks: 1, mods: Mods::default() });
    rest(&mut f);
    assert_eq!((tabs(&f), f.tabs.at), (["Загрузки", "А", "Музыка", "Документы"].map(String::from).to_vec(), 0));
    // The cross closes the one it is on, the wheel any.
    let cross = f.tab_cross(1);
    click(&mut f, cross, 1, Mods::default());
    let r = f.tab_rect(2);
    f.middle(Mouse { x: r.cx(), y: r.cy(), clicks: 1, mods: Mods::default() });
    rest(&mut f);
    assert_eq!((tabs(&f), f.folder()), (vec!["Загрузки".to_string(), "Музыка".into()], at("Загрузки").as_path()));
    let plus = f.plus_rect();
    click(&mut f, plus, 1, Mods::default());
    assert_eq!((f.tab_count(), f.tabs.at), (3, 1));
}

#[test]
fn a_folder_opens_in_a_tab_and_files_go_into_one() {
    let mut f = finder(View::List, (1000.0, 500.0), 146.0);
    let r = cell(&f, 0, "Документы");
    f.middle(Mouse { x: r.cx(), y: r.cy(), clicks: 1, mods: Mods::default() });
    rest(&mut f);
    assert_eq!((tabs(&f), f.tabs.at), (vec!["А".to_string(), "Документы".into()], 0));
    // Files are carried onto the other tab: they would go into its folder, and after a while it comes to the front.
    let (file, tab) = (cell(&f, 0, "заметка.txt"), f.tab_rect(1));
    f.press(Mouse { x: file.cx(), y: file.cy(), clicks: 1, mods: Mods::default() });
    f.pointer_moved(tab.cx(), tab.cy());
    assert_eq!(f.takes(), Some(at("Документы").as_path()));
    rest(&mut f);
    assert_eq!((f.tabs.at, f.folder(), f.carrying()), (1, at("Документы").as_path(), Some(1)));
    f.release(Mouse { x: tab.cx(), y: tab.cy(), clicks: 1, mods: Mods::default() });
    assert_eq!(answer(&mut f).last(), Some(&Act::Do(Job::Move { files: vec![at("заметка.txt")], into: at("Документы") })));
    // Into a window of its own.
    let row = |f: &Finder, text: &str| menus::of_tab(&f.facts(), 1).into_iter().find(|i| i.text == text).unwrap().command;
    let leave = row(&f, "Переместить вкладку в новое окно").unwrap();
    f.run(leave);
    assert!(answer(&mut f).contains(&Act::NewWindow(at("Документы"))) && f.tab_count() == 1);
    assert_eq!(menus::of_tab(&f.facts(), 0).iter().filter(|i| i.command.is_some()).count(), 2, "alone it can be closed or get company");
}

#[test]
fn a_search_belongs_to_its_tab() {
    let mut f = finder(View::Columns, (1000.0, 500.0), 146.0);
    f.new_tab(&at("Документы"), true);
    f.start_search();
    "зам".chars().for_each(|c| f.letter(c));
    answer(&mut f);
    f.select_tab(1);
    assert!(answer(&mut f).contains(&Act::Search(None)) && !f.search.open);
    f.select_tab(0);
    assert_eq!((f.shape(), f.rows.len()), (View::List, 1));
    assert!(answer(&mut f).contains(&Act::Search(Some((at(""), "зам".into())))));
}

#[test]
fn a_path_can_be_typed() {
    let mut f = finder(View::Columns, (1000.0, 500.0), 146.0);
    f.run(Command::PathBar);
    let foot = f.foot();
    f.key(Key::Char('l'), CTRL);
    near(f.foot() - foot, PATH_BAR, 0.01);
    assert_eq!(f.address.as_ref().unwrap().field.parts().1, HOME, "the old path is chosen, and goes with the first letter");
    f.paste_text("D:\\Проба");
    picture(&mut f, 1.0);
    assert_eq!(f.spot(500.0, f.path_rect().cy()), Spot::Field);
    f.key(Key::Enter, Mods::default());
    assert_eq!(answer(&mut f), [Act::GoTo("D:\\Проба".into())]);
    assert!(f.address.is_none() && f.foot() == foot);
    // Escape and a click elsewhere leave everything as it is, and so does the same path.
    for leave in 0..3 {
        f.run(Command::GoTo);
        picture(&mut f, 1.0);
        match leave {
            0 => assert!(f.key(Key::Escape, Mods::default())),
            1 => assert!(f.key(Key::Enter, Mods::default())),
            _ => click(&mut f, Rect::new(700.0, 300.0, 1.0, 1.0), 1, Mods::default()),
        }
        assert!(f.address.is_none() && answer(&mut f).is_empty() && f.folder() == at(""));
    }
    // A click behind the names of the path does the same as the key.
    f.run(Command::PathBar);
    picture(&mut f, 1.0);
    let line = f.path_rect();
    click(&mut f, Rect::new(line.right() - 60.0, line.y, 20.0, line.h), 1, Mods::default());
    assert!(f.address.is_some());
}

#[test]
fn the_programs_for_a_file_stand_in_a_branch() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let program = |id: &str| Program { id: id.into(), name: id.to_uppercase(), icon: None };
    let row = |f: &Finder| menus::of_file(&f.facts()).into_iter().find(|i| i.text.starts_with("Открыть в программе"));
    let menu = |f: &mut Finder| f.take_acts().into_iter().find_map(|a| if let Act::Menu(rows, ..) = a { Some(rows) } else { None });
    let r = cell(&f, 0, "заметка.txt");
    let m = Mouse { x: r.cx(), y: r.cy(), clicks: 1, mods: Mods::default() };
    f.context(m);
    // The menu waits for the answer, but not for ever.
    f.step(0.05);
    let acts = f.take_acts();
    assert!(acts.contains(&Act::Programs("txt".into())) && !acts.iter().any(|a| matches!(a, Act::Menu(..))));
    (0..20).for_each(|_| {
        f.step(0.01);
    });
    let rows = menu(&mut f).expect("it opens without them");
    assert!(rows.iter().any(|i| i.command == Some(Command::OpenWith)));
    f.set_programs("txt".into(), vec![program("a"), program("b")]);
    f.context(m);
    f.step(0.01);
    let own = menu(&mut f).unwrap().into_iter().find(|i| i.text == "Открыть в программе").unwrap();
    assert_eq!(own.more.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["A (по умолчанию)", "", "B", "", "Другая…"]);
    f.run(own.more[2].command.clone().unwrap());
    assert_eq!(answer(&mut f), [Act::OpenIn(vec![at("заметка.txt")], "b".into())]);
    // Several of one kind can be opened together, and nothing of the sort is offered for a folder.
    f.listed(&at(""), rows_of(&["а.txt", "б.TXT", "в.png", "Папка"]));
    f.choose_none();
    pick(&mut f, 0, "а.txt", Mods::default());
    pick(&mut f, 0, "б.TXT", CTRL);
    assert_eq!(row(&f).unwrap().more.len(), 4, "without the question of Windows, which is about one file");
    pick(&mut f, 0, "в.png", CTRL);
    assert!(row(&f).is_none());
    pick(&mut f, 0, "Папка", Mods::default());
    assert!(row(&f).is_none());
}

fn rows_of(names: &[&str]) -> List {
    rows(&at(""), names)
}

#[test]
fn recent_folders_are_in_the_menu_go() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let recent = |f: &Finder| menus::go(&f.facts()).into_iter().find(|i| i.text == "Недавние папки").unwrap();
    assert!(recent(&f).more.is_empty() && recent(&f).command.is_none(), "grey as long as there are none");
    f.set_recent(&[at(""), at("Документы/Отчёты"), at("Музыка")]);
    assert_eq!(recent(&f).more.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["Отчёты", "Музыка"], "without the one on view");
}

#[test]
fn preferences_survive_a_round_trip() {
    let p = Prefs { view: View::Icons, grid: Grid { size: 96, spacing: 8, text: 14, right: true, background: 2 }, order: Order { by: Sort::Size, back: true, folders_first: true, hidden: false }, size: (1000.0, 640.0), side: 180.0, side_open: false, preview: true, path_bar: false, status_bar: true, tab_bar: true, toolbar: false };
    assert_eq!(Prefs::parse(&p.text()), p);
    assert_eq!(Prefs::parse("view=\nsize=axb\nside=\non=\nsort=99"), Prefs::default());
    assert_eq!(Prefs::parse("size=1x1").size, LEAST);
    assert_eq!(Prefs::parse("size=NaNxinf\nside=NaN"), Prefs::default());
}

#[test]
fn the_selection_is_blue_only_with_the_keyboard() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    f.set_dark(true);
    pick(&mut f, 0, "Музыка", Mods::default());
    let r = cell(&f, 0, "Музыка");
    let colour = |f: &mut Finder| {
        let (px, w, _) = picture(f, 1.0);
        px[((r.y + 3.0) as i32 * w + r.x as i32 + 300) as usize]
    };
    // Frames 250 and 471: 1, 76, 201 with it and 60, 60, 60 without.
    let [b, g, r0, _] = colour(&mut f);
    let near = |v: u8, want: u8| assert!(v.abs_diff(want) < 8, "{v} and not {want}");
    [(r0, 1), (g, 76), (b, 201)].into_iter().for_each(|(v, w)| near(v, w));
    f.set_active(false);
    colour(&mut f)[..3].iter().for_each(|v| near(*v, 60));

}

/// The finder with the pointer on one of its three buttons, pressed and let go there.
fn press_light(f: &mut Finder, i: usize, mods: Mods) -> Vec<Act> {
    let r = f.light_rect(i);
    let m = Mouse { x: r.cx(), y: r.cy(), clicks: 1, mods };
    f.pointer_moved(m.x, m.y);
    f.press(m);
    f.release(m);
    f.take_acts()
}

#[test]
fn the_title_bar_uses_the_same_full_display_as_the_green_button() {
    let mut f = finder(View::List, (900.0, 500.0), 160.0);
    let press = |f: &mut Finder, clicks, alt| {
        let m = Mouse { x: 121.0, y: 25.0, clicks, mods: Mods { alt, ..Mods::default() } };
        f.press(m);
        f.release(m);
        f.take_acts()
    };
    assert_eq!(press(&mut f, 1, false), [Act::Grab]);
    assert_eq!(press(&mut f, 2, true), [Act::Zoom]);
    assert_eq!(press(&mut f, 2, false), [Act::Full]);
    f.set_full(true);
    assert_eq!(press(&mut f, 2, false), [Act::Full]);
    assert_eq!(press(&mut f, 2, true), [Act::Full]);
}

#[test]
fn the_green_button_leads_to_full_screen_and_back() {
    let mut f = finder(View::List, (900.0, 500.0), 160.0);
    assert_eq!(press_light(&mut f, 2, Mods::default()), [Act::Full]);
    assert_eq!(press_light(&mut f, 2, Mods { alt: true, ..Mods::default() }), [Act::Zoom], "with Alt it only fills the room there is");
    assert_eq!(press_light(&mut f, 1, Mods::default()), [Act::Minimize]);
    f.set_full(true);
    assert_eq!(press_light(&mut f, 2, Mods { alt: true, ..Mods::default() }), [Act::Full]);
    assert_eq!(press_light(&mut f, 1, Mods::default()), [], "scene 98: the middle one is grey");
    f.run(Command::Minimize);
    assert_eq!(f.take_acts(), []);
}

#[test]
fn keys_lead_to_full_screen_and_escape_out_of_it() {
    let mut f = finder(View::List, (900.0, 500.0), 160.0);
    let (none, both) = (Mods::default(), Mods { ctrl: true, alt: true, ..Mods::default() });
    assert!(f.key(Key::F11, none));
    assert!(f.key(Key::Char('f'), both));
    assert_eq!(f.take_acts(), [Act::Full, Act::Full]);
    // Escape does not lead into it, and first closes what is open.
    f.key(Key::Down, none);
    f.take_acts();
    f.set_full(true);
    f.start_search();
    f.key(Key::Escape, none);
    assert!(!f.take_acts().contains(&Act::Full));
    let chosen = f.chosen().len();
    f.key(Key::Escape, none);
    assert!(f.take_acts() == [Act::Full] && f.chosen().len() == chosen, "what is chosen stays so");
    f.set_full(false);
    f.key(Key::Escape, none);
    assert!(!f.take_acts().contains(&Act::Full));
}

#[test]
fn the_menu_under_the_green_button_waits() {
    let mut f = finder(View::List, (900.0, 500.0), 160.0);
    let run = |f: &mut Finder, seconds: f32| (0..(seconds * 100.0).round() as usize).find(|_| {
        f.step(0.01);
        f.take_acts().iter().any(|a| matches!(a, Act::Tiles(_)))
    });
    let r = f.light_rect(2);
    // Scene 95: the pointer is there at 0.166 s, and the menu between 0.916 and 1.033 s.
    f.pointer_moved(r.cx(), r.cy());
    let after = run(&mut f, 3.0).unwrap() as f32 * 0.01;
    assert!((0.75..0.87).contains(&after), "{after}");
    assert_eq!(run(&mut f, 3.0), None, "once is enough");
    f.pointer_moved(300.0, 300.0);
    f.step(0.01);
    // A look in passing and a click bring nothing, nor does full screen.
    f.pointer_moved(r.cx(), r.cy());
    assert_eq!(run(&mut f, 0.7), None);
    f.pointer_moved(300.0, 300.0);
    f.step(0.01);
    press_light(&mut f, 2, Mods::default());
    assert_eq!(run(&mut f, 3.0), None);
    f.pointer_moved(300.0, 300.0);
    f.step(0.01);
    f.set_full(true);
    f.pointer_moved(r.cx(), r.cy());
    assert_eq!(run(&mut f, 3.0), None);
}

#[test]
fn in_full_screen_there_are_no_corners() {
    let mut f = finder(View::List, (600.0, 400.0), 160.0);
    let mut text = Text::new();
    let pane = Pane::new(glass(true), &Backdrop::flat([60, 60, 60]));
    let mut c = Canvas::new(600, 400);
    let mut corner = |f: &mut Finder| {
        c.clear();
        f.refresh();
        let (w, h) = (c.w, c.h);
        f.paint(&mut Surface::new(&mut c.px, w, h), &mut text, &pane, (0.0, 0.0), 1.0);
        (c.px[0][3], c.px[2 * 600 + 2][3], c.px[399 * 600 + 599][3], c.px[300 * 600 + 599])
    };
    f.set_dark(true);
    let round = corner(&mut f);
    assert_eq!((round.0, round.1, round.2), (0, 0, 0));
    f.set_corners(0.4);
    assert_eq!(corner(&mut f).0, 0);
    f.set_corners(0.0);
    let full = corner(&mut f);
    assert_eq!((full.0, full.1, full.2), (255, 255, 255));
    assert_ne!(full.3, round.3, "the line around the window is gone too");
}

#[test]
fn the_menus_know_of_full_screen() {
    let mut f = finder(View::List, (900.0, 500.0), 160.0);
    let row = |f: &Finder, c: Command| menus::view(&f.facts()).into_iter().chain(menus::placing(&f.facts())).find(|i| i.command.as_ref() == Some(&c)).map(|i| i.text);
    assert_eq!(row(&f, Command::FullScreen).as_deref(), Some("Во весь экран"));
    assert!(row(&f, Command::Put(Tile::Left)).is_some() && row(&f, Command::PutBack).is_none());
    f.placed = true;
    assert!(row(&f, Command::PutBack).is_some());
    f.set_full(true);
    assert_eq!(row(&f, Command::FullScreen).as_deref(), Some("Выйти из полноэкранного режима"));
    assert!(row(&f, Command::Put(Tile::Left)).is_none(), "there is no room next to it");
}

#[test]
fn gallery_keeps_the_selection_and_the_strip_follows_the_keyboard() {
    let mut f = finder(View::Icons, (960.0, 480.0), 146.0);
    pick(&mut f, 0, "заметка.txt", Mods::default());
    assert!(f.key(Key::Char('4'), CTRL));
    assert_eq!(f.shape(), View::Gallery);
    assert_eq!(Prefs::parse(&f.prefs.text()), f.prefs);
    assert_eq!(f.chosen()[0].path, at("заметка.txt"));
    assert!(answer(&mut f).contains(&Act::Preview(at("заметка.txt"))));
    assert!(f.gallery().1.is_some());
    f.run(Command::Preview);
    assert!(f.gallery().1.is_none());
    assert_eq!(f.want_preview, Some(at("заметка.txt")));
    let menu = menus::view(&f.facts());
    assert!(menu.iter().any(|i| i.command == Some(Command::Show(View::Gallery))));
    assert!(f.tools().iter().any(|(t, _)| *t == Tool::Show(View::Gallery)));
    let names = (0..100).map(|i| format!("{i}.png")).collect::<Vec<_>>();
    f.listed(&at(""), rows(&at(""), &names.iter().map(String::as_str).collect::<Vec<_>>()));
    f.set_size(LEAST.0, LEAST.1);
    f.key(Key::End, Mods::default());
    rest(&mut f);
    let r = f.lead_rect().unwrap();
    assert!(f.body().contains(r.cx(), r.cy()));
    assert_eq!(f.chosen()[0].name, "99.png");
    assert_eq!(f.pan.at(), f.pan_most());
    f.key(Key::Left, Mods { shift: true, ..Mods::default() });
    assert_eq!(f.chosen().len(), 2);
    assert!(f.key(Key::Char('a'), Mods { shift: true, ..CTRL }));
    assert!(f.chosen().is_empty());
    assert_eq!(f.want_preview, None);
    f.key(Key::Home, Mods::default());
    rest(&mut f);
    assert_eq!(f.pan.at(), 0.0);
    f.wheel(250.0, 160.0, 0.0, 2.0);
    rest(&mut f);
    assert!(f.pan.at() > 0.0);
    pick(&mut f, 0, "3.png", Mods::default());
    assert_eq!(f.chosen()[0].name, "3.png");
    let r = f.gallery().0;
    assert_eq!(f.spot(r.cx(), r.cy()), Spot::File(0, 3, false));
    f.key(Key::F2, Mods::default());
    picture(&mut f, 1.5);
    assert!(f.rename.as_ref().unwrap().place.at.w > 0.0);
}

#[test]
fn gallery_opens_once_and_deselect_survives_reload() {
    let mut f = finder(View::Gallery, (960.0, 480.0), 146.0);
    assert_eq!(f.chosen()[0].path, at("Документы"));
    let r = f.cell(0, 0);
    click(&mut f, r, 2, Mods::default());
    assert_eq!(f.folder(), at("Документы"));
    assert_eq!(f.chosen()[0].name, "Отчёты");
    f.run(Command::Deselect);
    f.listed(&at("Документы"), rows(&at("Документы"), &["заметка.txt"]));
    assert!(f.chosen().is_empty());
    f.listed(&at("Документы"), rows(&at("Документы"), &[]));
    f.key(Key::Right, Mods::default());
    assert!(f.chosen().is_empty());
    picture(&mut f, 1.0);
}

#[test]
fn moving_an_entry_or_changing_a_picture_at_the_same_path_does_not_use_stale_data() {
    let mut f = finder(View::Gallery, (960.0, 480.0), 146.0);
    f.key(Key::End, Mods::default());
    f.listed(&at(""), rows(&at(""), &["заметка.txt", "a.txt", "b.txt", "c.txt"]));
    assert_eq!(f.chosen()[0].name, "заметка.txt");
    let preview = |v| Preview {
        path: at("заметка.txt"),
        picture: Some(Arc::new(Bitmap::new(32, 32, vec![[v, 90, 90, 255]; 1024]))),
        photo: true,
        ..Preview::default()
    };
    f.previewed(preview(20));
    let (a, _, _) = picture(&mut f, 1.0);
    f.previewed(preview(200));
    let (b, _, _) = picture(&mut f, 1.0);
    assert!(a != b);
    f.key(Key::Right, Mods::default());
    assert_eq!(f.chosen()[0].name, "a.txt");
}

#[test]
fn the_dock_is_offered_only_when_it_is_there_and_shortcuts_can_reveal_their_original() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    f.listed(&at(""), rows(&at(""), &["file.LNK", "other.txt"]));
    pick(&mut f, 0, "file.LNK", Mods::default());
    let offered = |items: &[menus::Row], c: Command| items.iter().any(|i| i.command == Some(c.clone()));
    assert!(!offered(&menus::file(&f.facts()), Command::Keep));
    assert!(offered(&menus::of_file(&f.facts()), Command::Original));
    f.run(Command::Original);
    assert!(answer(&mut f).contains(&Act::Original(at("file.LNK"))));
    f.dock = true;
    assert!(offered(&menus::file(&f.facts()), Command::Keep));
    f.run(Command::Keep);
    assert!(answer(&mut f).contains(&Act::Keep(at("file.LNK"))));
    pick(&mut f, 0, "other.txt", Mods::default());
    assert!(!offered(&menus::file(&f.facts()), Command::Original));
    f.choose_all();
    f.run(Command::Keep);
    assert!(!answer(&mut f).iter().any(|a| matches!(a, Act::Keep(_))));
}

#[test]
fn menu_facts_survive_mouse_motion_but_never_a_new_selection_or_a_program_reply() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let initial = f.facts();
    f.pointer_moved(240.0, 130.0);
    assert!(f.matches_menu(&initial));
    pick(&mut f, 0, "заметка.txt", Mods::default());
    assert!(!f.matches_menu(&initial));
    let one = f.facts();
    f.set_programs("txt".into(), Vec::new());
    assert!(!f.matches_menu(&one));
    let next = f.facts();
    f.set_recent(&[at("Музыка")]);
    assert!(!f.matches_menu(&next));
    let changed = f.facts();
    f.clip = 1;
    assert!(!f.matches_menu(&changed));
}

#[test]
fn view_options_keep_old_preferences_and_clamp_bad_dimensions() {
    assert_eq!(Prefs::parse("view=icons\nsize=849x435").grid, Grid::default());
    assert_eq!(Prefs::parse("grid=1,200,30,1").grid, Grid { size: 32, spacing: 40, text: 16, right: true, background: 0 });
    assert_eq!(Prefs::parse("grid=200,x,0,9").grid, Grid { size: 128, spacing: 16, text: 10, right: false, background: 0 });
    let large = Grid { size: 128, right: true, ..Default::default() };
    assert!(!large.metrics(139.0).right);
    assert!(large.metrics(139.0).size <= 139.0 - 16.0);
    assert!(large.metrics(280.0).right);
}

#[test]
fn resizing_and_moving_the_caption_keeps_the_mouse_and_quick_look_in_step() {
    let (keys, plain) = (Mods { ctrl: true, ..Mods::default() }, Mods::default());
    let mut f = finder(View::Icons, (849.0, 435.0), 147.0);
    assert!(f.key(Key::Char('j'), keys));
    assert_eq!(f.options, Some(0));
    let track = options::track(f.option_row(1));
    let start = Mouse { x: track.x, y: track.cy(), clicks: 1, mods: plain };
    f.press(start);
    assert_eq!(f.prefs.grid.size, 32);
    f.pointer_moved(track.right() + 40.0, track.cy() + 20.0);
    f.release(start);
    assert_eq!(f.prefs.grid.size, 128);
    f.wheel(track.cx(), track.cy(), 0.0, 1.0);
    assert_eq!(f.prefs.grid.size, 124);
    for key in [Key::Right, Key::Down, Key::Right, Key::Down, Key::Left, Key::Tab, Key::Enter] {
        assert!(f.key(key, plain));
    }
    assert_eq!(f.prefs.grid, Grid { size: 128, spacing: 18, text: 11, right: true, background: 0 });
    f.key(Key::Escape, plain);
    assert_eq!(f.options, None);
    assert_eq!(f.per_row(), 2);
    let cell = cell(&f, 0, "Музыка");
    let (icon, label) = (f.metrics().icon(cell), f.metrics().label(cell));
    assert!(icon.right() < label.x);
    assert!(matches!(f.spot(label.cx(), label.cy()), Spot::File(.., true)));
    assert!(matches!(f.spot(icon.cx(), icon.cy()), Spot::File(.., false)));
    click(&mut f, label, 1, plain);
    assert_eq!(f.chosen()[0].name, "Музыка");
    assert_eq!(f.lead_rect(), Some(icon));
    f.run(Command::ViewOptions);
    let reset = f.option_row(7);
    click(&mut f, reset, 1, plain);
    assert_eq!(f.prefs.grid, Grid::default());
    f.key(Key::Char('j'), keys);
    assert_eq!(f.options, None);
    assert_eq!(f.chosen()[0].name, "Музыка");
}

#[test]
fn the_view_panel_fits_a_small_window_and_leaves_no_marks_when_closed() {
    for (view, dark) in [(View::Icons, false), (View::Icons, true), (View::List, false), (View::Gallery, true), (View::Columns, true)] {
        let mut f = finder(view, LEAST, 182.0);
        f.set_dark(dark);
        let (before, w, h) = picture(&mut f, 1.5);
        f.run(Command::ViewOptions);
        let panel = f.options_rect();
        assert!(panel.y >= 10.0 && panel.right() < LEAST.0 && panel.bottom() <= LEAST.1 - 10.0);
        let mut px = before.clone();
        let (mut text, pane) = (Text::new(), Pane::new(glass(dark), &Backdrop::flat([90, 90, 90])));
        let mut draw = |f: &mut Finder, px: &mut Vec<[u8; 4]>| f.paint(&mut Surface::new(px, w, h), &mut text, &pane, (0.0, 0.0), 1.5);
        assert!(draw(&mut f, &mut px).is_some());
        assert!(px != before);
        assert!(draw(&mut f, &mut px).is_none());
        let shown = px.clone();
        f.dirty.side = true;
        draw(&mut f, &mut px);
        assert!(px == shown);
        let m = Mouse { x: panel.right() + 25.0, y: panel.cy(), ..Mouse::default() };
        f.press(m);
        f.release(m);
        assert_eq!(f.options, None);
        draw(&mut f, &mut px);
        assert!(px == before, "{view:?} {dark}");
    }
}

#[test]
fn view_controls_do_not_send_space_or_a_click_through_to_the_files() {
    let mut f = finder(View::Gallery, (900.0, 540.0), 147.0);
    let file = f.chosen()[0].path.clone();
    f.run(Command::ViewOptions);
    f.key(Key::Enter, Mods::default());
    assert!(f.take_acts().iter().any(|a| matches!(a, Act::Menu(..))));
    let preview = f.option_row(3);
    click(&mut f, preview, 1, Mods::default());
    assert!(!f.prefs.preview);
    f.letter(' ');
    assert!(f.prefs.preview);
    assert_eq!(f.chosen()[0].path, file);
    assert!(f.take_acts().is_empty());
    assert!(f.key(Key::Char('2'), Mods { ctrl: true, ..Mods::default() }));
    assert_eq!(f.shape(), View::List);
    assert_eq!(f.options, None);
}

#[test]
fn the_redrawn_regions_accumulate_until_the_frame_is_drawn() {
    let mut dirty = Dirty::default();
    dirty.include(Rect::new(340.0, 0.0, -25.0, 50.0));
    assert_eq!(dirty.part, None);
    dirty.include(Rect::new(128.0, 420.0, 440.0, 80.0));
    dirty.include(Rect::new(98.0, 30.0, 115.0, 220.0));
    assert_eq!(dirty.part, Some(Rect::new(98.0, 30.0, 470.0, 470.0)));
}

#[test]
fn returning_to_a_file_type_superseded_in_the_menu_queue_asks_again() {
    let mut f = finder(View::List, (720.0, 360.0), 146.0);
    for word in ["txt", "png", "txt"] {
        f.ending = Some(word.into());
        assert!(f.ask_programs() && f.ask_programs());
        assert_eq!(f.take_acts(), vec![Act::Programs(word.into())]);
    }
    f.set_programs("png".into(), vec![]);
    assert!(f.ask_programs());
    assert!(f.take_acts().is_empty());
    f.set_programs("txt".into(), vec![]);
    assert!(!f.ask_programs());
    for i in 0..100 {
        f.set_programs(format!("other{i}"), vec![]);
    }
    assert!(f.programs.len() <= 24);
    assert!(!f.ask_programs());
}

fn photos(count: usize, changed: u64) -> List {
    List::Ready(Arc::new((0..count).map(|i| {
        let mut e = entry(HOME, &format!("кадр{i}.png"), 120);
        e.changed = changed;
        e.icon = Icon::Own(e.path.clone());
        Arc::new(e)
    }).collect()))
}

#[test]
fn only_visible_photos_stay_in_the_queue_even_before_the_first_reply() {
    let mut f = finder(View::Icons, (800.0, 450.0), 150.0);
    f.listed(&at(""), photos(2000, 1));
    let mut canvas = Canvas::new(800, 450);
    let mut text = Text::new();
    let pane = Pane::new(glass(false), &Backdrop::flat([90, 90, 90]));
    let mut batch = |f: &mut Finder| {
        f.paint(&mut Surface::new(&mut canvas.px, 800, 450), &mut text, &pane, (0.0, 0.0), 1.0);
        f.take_acts().into_iter().find_map(|a| if let Act::Icons(icons) = a { Some(icons) } else { None })
    };
    let first = batch(&mut f).unwrap();
    let first_photo = Icon::Own(at("кадр0.png"));
    assert!(first.contains(&first_photo) && first.len() < 60);
    f.dirty.side = true;
    assert_eq!(batch(&mut f), None);
    assert!(f.asked.contains(&first_photo));
    let most = f.scroll_most(0);
    f.columns[0].scroll.jump(most, most);
    f.dirty.main = true;
    let last = batch(&mut f).unwrap();
    assert!(last.contains(&Icon::Own(at("кадр1999.png"))));
    assert!(!last.contains(&first_photo));
    f.columns[0].scroll.jump(0.0, most);
    f.dirty.main = true;
    assert_eq!(batch(&mut f), Some(first));
    f.refresh();
    assert_eq!(batch(&mut f), None);
}

#[test]
fn a_file_replaced_in_place_reloads_the_preview_and_the_icon_once() {
    let mut f = finder(View::Gallery, (820.0, 460.0), 146.0);
    f.listed(&at(""), photos(1, 1));
    f.key(Key::Home, Mods::default());
    let path = at("кадр0.png");
    let icon = Icon::Own(path.clone());
    let preview = Act::Preview(path.clone());
    assert!(answer(&mut f).contains(&preview));
    f.previewed(Preview { path: path.clone(), ..Default::default() });
    picture(&mut f, 1.0);
    assert!(f.icons.contains_key(&icon) && f.preview().is_some());
    f.listed(&at(""), photos(1, 1));
    assert!(!answer(&mut f).contains(&preview));
    assert!(f.icons.contains_key(&icon) && f.preview().is_some());
    f.listed(&at(""), photos(1, 2));
    assert!(answer(&mut f).contains(&preview));
    assert!(!f.icons.contains_key(&icon) && f.preview().is_none());
    picture(&mut f, 1.0);
    assert!(f.icons.contains_key(&icon));
    assert_eq!(f.icon_bytes, f.icons.values().map(|b| b.pixel_bytes()).sum::<usize>());
}

#[test]
fn the_icon_cache_drops_invisible_sources_and_retains_the_current_viewport() {
    let mut f = finder(View::Icons, (820.0, 460.0), 146.0);
    f.listed(&at(""), photos(900, 1));
    let icon = Arc::new(Bitmap::new(64, 64, vec![[128, 120, 110, 255]; 4096]));
    for i in 0..900 {
        f.picture(Icon::Own(at(&format!("кадр{i}.png"))), icon.clone());
    }
    f.picture(Icon::Own(at("кадр0.png")), icon.clone());
    assert_eq!(f.icon_bytes, icon.pixel_bytes() * 900);
    picture(&mut f, 1.5);
    assert!(f.icons.len() < 60, "only visible sources should survive the pressure");
    assert!(f.icons.contains_key(&Icon::Own(at("кадр0.png"))));
    assert_eq!(f.icon_bytes, f.icons.values().map(|b| b.pixel_bytes()).sum::<usize>());
}

#[test]
fn the_sidebar_keeps_custom_folders_between_favorites_and_devices() {
    let mut f = finder(View::List, (760.0, 360.0), 146.0);
    let p = at("Мои проекты");
    f.listed(&at(""), rows(&at(""), &["Мои проекты", "Музыка", "статья.txt"]));
    pick(&mut f, 0, "Мои проекты", Mods::default());
    let add = Command::Favorite(p.clone(), true);
    let remove = Command::Favorite(p.clone(), false);
    assert!(menus::file(&f.facts()).iter().any(|i| i.command.as_ref() == Some(&add)));
    assert!(menus::of_file(&f.facts()).iter().any(|i| i.command.as_ref() == Some(&add)));
    f.run(add.clone());
    assert_eq!(answer(&mut f), vec![Act::Favorite(p.clone(), true)]);
    let before = f.facts();
    f.set_favorites(&[p.clone(), p.clone(), at("Музыка")]);
    assert!(!f.matches_menu(&before));
    assert_eq!(f.places.len(), places().len() + 1);
    assert_eq!(f.places[3].path, p);
    assert_eq!(f.places[3].label, "Мои проекты");
    assert!(f.places[4].location);
    f.run(add);
    assert!(answer(&mut f).is_empty());
    let mut plugged = places();
    plugged.push(Place { path: at("диск"), label: "диск".into(), sign: Sign::Drive, location: true });
    f.set_places(plugged);
    let last = f.place_rect(f.places.len() - 1);
    near(f.side_most(), (last.bottom() + 6.0 - f.side_rect().bottom()).max(0.0), 0.01);
    let r = f.place_rect(3);
    assert_eq!(f.drop_target(f.spot(r.cx(), r.cy()), r.cx()), Some(p.as_path()));
    f.context(Mouse { x: r.cx(), y: r.cy(), ..Mouse::default() });
    assert!(answer(&mut f).iter().any(|a| matches!(a, Act::Menu(items, ..) if items.iter().any(|i| i.command.as_ref() == Some(&remove)))));
    f.run(remove);
    assert_eq!(answer(&mut f), vec![Act::Favorite(p, false)]);
    f.set_favorites(&[]);
    pick(&mut f, 0, "Музыка", Mods::default());
    assert_eq!(f.facts().favorite, None);
    pick(&mut f, 0, "статья.txt", Mods::default());
    assert_eq!(f.facts().favorite, None);
}

#[test]
fn old_profiles_keep_the_toolbar_and_the_background_is_only_for_icons() {
    let old = Prefs::parse("on=1111000\ngrid=72,20,13,0");
    assert!(old.toolbar && !old.tab_bar);
    assert_eq!(old.grid.background, 0);
    assert_eq!(Prefs::parse("grid=72,20,13,0,9").grid.background, 0);
    for dark in [false, true] {
        let mut f = finder(View::Icons, (950.0, 644.0), 160.0);
        f.set_dark(dark);
        let (before, w, h) = picture(&mut f, 1.0);
        let pixel = ((h - 128) * w + w - 80) as usize;
        f.run(Command::ViewOptions);
        let row = f.option_row(6);
        let m = Mouse { x: options::swatch(row, 4), y: row.cy(), clicks: 1, ..Mouse::default() };
        f.press(m);
        f.release(m);
        assert_eq!(f.prefs.grid.background, 4);
        f.key(Key::Right, Mods::default());
        assert_eq!(f.prefs.grid.background, 0);
        f.key(Key::Left, Mods::default());
        assert_eq!(f.prefs.grid.background, 4);
        f.key(Key::Escape, Mods::default());
        assert_ne!(before[pixel], picture(&mut f, 1.0).0[pixel]);
        f.run(Command::Show(View::List));
        rest(&mut f);
        let list = picture(&mut f, 1.0).0;
        f.prefs.grid.background = 0;
        f.refresh();
        assert!(list == picture(&mut f, 1.0).0);
    }
}

#[test]
fn tabs_may_stay_unrolled_and_search_temporarily_shows_a_hidden_toolbar() {
    let mut f = finder(View::Columns, (920.0, 560.0), 160.0);
    let shift = Mods { shift: true, ..CTRL };
    let alt = Mods { alt: true, ..CTRL };
    assert!(!f.has_strip() && !f.tools().is_empty());
    assert!(f.key(Key::Char('t'), shift));
    rest(&mut f);
    assert!(f.has_strip() && f.tab_count() == 1);
    let new = Finder::new(f.folder(), f.prefs.clone());
    assert!(new.has_strip());
    f.key(Key::Char('t'), shift);
    rest(&mut f);
    assert!(!f.has_strip());
    f.key(Key::Char('t'), CTRL);
    f.key(Key::Char('t'), shift);
    rest(&mut f);
    assert!(f.has_strip() && !f.prefs.tab_bar && f.tab_count() == 2);
    f.key(Key::Char('t'), alt);
    assert!(f.tools().is_empty());
    f.key(Key::Char('f'), CTRL);
    rest(&mut f);
    assert!(f.search.open && !f.tools().is_empty());
    f.key(Key::Escape, Mods::default());
    rest(&mut f);
    assert!(!f.search.open && f.tools().is_empty());
    f.key(Key::Char('s'), alt);
    assert!(!f.prefs.side_open);
}

#[test]
fn a_large_drag_remembers_the_folder_until_the_target_or_modifier_changes() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    let files: Arc<[PathBuf]> = (0..10000).map(|i| at(&format!("Файл {i}.png"))).collect();
    let folder = cell(&f, 0, "Музыка");
    let (x, y) = (folder.cx(), folder.cy());
    f.carried_group(files.clone(), x, y, false);
    assert_eq!(f.moves_here(), Some(true));
    assert_eq!(f.takes(), Some(at("Музыка").as_path()));
    f.step(0.1);
    let held = f.drag.as_ref().unwrap().since;
    for n in 0..250 {
        f.carried_group(files.clone(), x + (n % 8) as f32, y, false);
    }
    assert_eq!(held, f.drag.as_ref().unwrap().since, "small movements must not reset the spring timer");
    assert_eq!(files.as_ptr(), f.carried_files().as_ptr());
    let blank = f.body().bottom() - 34.0;
    f.carried_group(files.clone(), x, blank, false);
    assert_eq!(f.takes(), None, "already here");
    f.carried_group(files.clone(), x, blank, true);
    assert_eq!(f.moves_here(), Some(false));
    f.carried_group(files.clone(), x, blank, false);
    assert_eq!(f.moves_here(), None);
    f.put_down(Mods::default());
    assert!(!answer(&mut f).iter().any(|a| matches!(a, Act::Do(_))));
    assert_eq!(Arc::strong_count(&files), 1);
    f.carried_group(files, x, y, false);
    f.carried_group(vec![at("Музыка")].into(), x, y, false);
    assert_eq!(f.takes(), None, "a different group cannot use the previous answer");
}

#[test]
fn long_sidebars_do_not_confuse_favorites_headings_and_disks() {
    let mut f = finder(View::List, (760.0, 360.0), 146.0);
    let favorites: Vec<_> = (0..2000).map(|i| at(&format!("Test {i}"))).collect();
    f.set_favorites(&favorites);
    assert_eq!(f.favorite_state(&at("TEST 15")), Some(true));
    let most = f.side_most();
    for pos in [0.0, 12.5, 1473.0, most * 0.6, most] {
        f.side_scroll.jump(pos, most);
        for i in 0..f.places.len() {
            let r = f.place_rect(i);
            if r.cy() > TOOLS && r.cy() < f.size().1 - 20.0 {
                assert_eq!(f.spot(r.cx(), r.cy()), input::Spot::Place(i));
            }
        }
        near(f.side_most(), most, 0.02);
    }
    let heading = f.place_rect(f.places.len() - 2);
    assert_eq!(f.place_at(heading.cx(), heading.cy() - HEADING_BEFORE), None);
}

#[test]
fn the_seven_tags_work_for_files_folders_and_mixed_selections() {
    let mut f = finder(View::List, (900.0, 500.0), 146.0);
    f.run(Command::Tag(Some(Tag::Blue)));
    assert!(answer(&mut f).is_empty());
    let mut tags = Tags::default();
    let mut mark = |f: &mut Finder, colour| {
        f.run(Command::Tag(colour));
        let acts = answer(f);
        let [Act::Mark(files, tag)] = acts.as_slice() else { panic!("tag command") };
        assert_eq!(*tag, colour);
        assert!(tags.toggle(files, *tag));
        let before = f.facts();
        f.set_tags(Arc::new(tags.clone()));
        assert!(!f.matches_menu(&before));
    };
    pick(&mut f, 0, "заметка.txt", Mods::default());
    mark(&mut f, Some(Tag::Blue));
    assert_eq!(f.facts().tags, (Tag::Blue.bit(), true));
    pick(&mut f, 0, "Музыка", CTRL);
    assert_eq!(f.chosen().len(), 2);
    assert_eq!(f.facts().tags, (0, true));
    for tag in Tag::ALL {
        mark(&mut f, Some(tag));
    }
    assert_eq!(f.facts().tags, (127, true));
    for rows in [menus::file(&f.facts()), menus::of_file(&f.facts())] {
        let tags = rows.iter().find(|r| r.more.iter().any(|i| i.command == Some(Command::Tag(None)))).unwrap();
        assert_eq!(tags.more.iter().filter(|i| i.picture.is_some() && i.checked).count(), 7);
    }
    mark(&mut f, Some(Tag::Grey));
    assert_eq!(f.facts().tags, (63, true));
    mark(&mut f, None);
    assert_eq!(f.facts().tags, (0, false));
    assert_eq!(f.chosen().len(), 2);
}

#[test]
fn tags_and_pins_follow_the_real_names_of_moved_directories() {
    let a = at("Исходные");
    let b = at("Новые/Исходные (2)");
    let mut tags = Arc::new(Tags::default());
    let mut pins = vec![a.clone(), a.join("Проект"), at("Исходные копия")];
    let mut first = Arc::new(entry(&a.to_string_lossy(), "Фото.png", 152));
    let before = first.clone();
    Arc::make_mut(&mut tags).toggle(std::slice::from_ref(&first), Some(Tag::Orange));
    let shared = tags.clone();
    assert_eq!(Tags::follow(&mut tags, &mut pins, &[(a.clone(), b.clone())]), (true, true));
    Arc::make_mut(&mut first).path = b.join("Фото.png");
    assert_eq!(tags.bits(&first), Tag::Orange.bit());
    assert_eq!(tags.bits(&before), 0);
    assert_eq!(shared.bits(&before), Tag::Orange.bit(), "already queued snapshots are immutable");
    assert_eq!(pins, [b.clone(), b.join("Проект"), at("Исходные копия")]);
    let e = Arc::make_mut(&mut first);
    e.changed += 1;
    assert_ne!(tags.bits(e), 0, "an edit keeps the tag");
    e.created += 1;
    assert_eq!(tags.bits(e), 0, "a different file with the same name does not inherit it");
    assert_eq!(Tags::follow(&mut tags, &mut pins, &[(b, a.clone())]), (true, true));
    assert_eq!(tags.bits(&before), Tag::Orange.bit());
    assert_eq!(pins[0], a);
}

#[test]
fn the_same_marks_are_visible_in_all_four_views_and_leaving_them_clears_the_dots() {
    for view in [View::List, View::Icons, View::Columns, View::Gallery] {
        let mut f = finder(view, (840.0, 480.0), 146.0);
        f.show_files(&[at("заметка.txt")]);
        rest(&mut f);
        let mut tags = Tags::default();
        for colour in Tag::ALL {
            tags.toggle(f.chosen(), Some(colour));
        }
        let (before, w, h) = picture(&mut f, 1.5);
        let (mut text, pane) = (Text::new(), Pane::new(glass(false), &Backdrop::flat([90, 90, 90])));
        let mut px = before.clone();
        let mut draw = |f: &mut Finder, px: &mut Vec<[u8; 4]>| f.paint(&mut Surface::new(px, w, h), &mut text, &pane, (0.0, 0.0), 1.5);
        f.set_tags(Arc::new(tags));
        assert!(draw(&mut f, &mut px).is_some());
        assert!(before != px, "{view:?}");
        f.set_tags(Arc::default());
        draw(&mut f, &mut px);
        assert!(before == px, "{view:?}");
    }
}

// ---- manual icon positions (scenes 149–158)

fn move_icons(f: &mut Finder, name: &str, dx: f32, dy: f32) -> Vec<Act> {
    let r = f.metrics().icon(cell(f, 0, name));
    let grab = Mouse { x: r.cx(), y: r.cy(), clicks: 1, mods: Mods::default() };
    f.press(grab);
    f.pointer_moved(grab.x + dx, grab.y + dy);
    f.release(Mouse { x: grab.x + dx, y: grab.y + dy, ..grab });
    answer(f)
}

#[test]
fn an_icon_can_stand_between_cells_and_the_old_place_is_free() {
    let mut f = finder(View::Icons, (849.0, 500.0), 146.0);
    let at = f.cell(0, 0);
    let move_it = move_icons(&mut f, "Документы", 281.0, 192.0);
    assert!(move_it.iter().any(|a| matches!(a, Act::Arrange(_))));
    assert!(!move_it.iter().any(|a| matches!(a, Act::Do(_))));
    assert_eq!(f.facts().manual, Some(true));
    let placed = f.cell(0, 0);
    near(placed.x, at.x + 281.0, 0.001);
    near(placed.y, at.y + 192.0, 0.001);
    assert!(matches!(f.spot(at.cx(), at.cy()), Spot::Blank(_)));
    assert!(matches!(f.spot(placed.cx(), placed.cy()), Spot::File(0, 0, _)));
    assert_eq!(f.lead_rect(), Some(f.metrics().icon(placed)));
    let anchor = f.metrics().icon(placed);
    f.press(Mouse { x: anchor.right() + 14.0, y: anchor.bottom() + 40.0, clicks: 1, mods: Mods::default() });
    f.pointer_moved(anchor.cx(), anchor.cy());
    assert_eq!(f.chosen()[0].name, "Документы");
    f.lost();
    f.key(Key::F2, Mods::default());
    let _ = picture(&mut f, 1.5);
    assert!(f.rename.is_some());
    f.key(Key::Escape, Mods::default());
    f.run(Command::CleanUp);
    assert!(f.free_grid.is_none());
    assert_eq!(f.cell(0, 0), at);
}

#[test]
fn a_manual_layout_scrolls_sideways_on_resize_and_returns_with_the_folder() {
    let mut f = finder(View::Icons, (849.0, 500.0), 146.0);
    f.run(Command::Manual);
    let before = f.cell(0, 3);
    f.set_size(480.0, 468.0);
    let after = f.cell(0, 3);
    assert_eq!(before, after);
    assert!(f.pan_most() > 0.0);
    f.step(0.25);
    assert!(f.pan.light() > 0.0);
    f.key(Key::End, Mods::default());
    for _ in 0..120 { f.step(1.0 / 60.0); }
    assert!(f.cell(0, 3).right() <= f.body().right() + 1.0);
    let end = f.cell(0, 3);
    assert!(matches!(f.spot(end.cx(), end.cy()), Spot::File(0, 3, _)));
    f.set_view(View::List);
    assert_eq!(f.facts().manual, None);
    f.set_view(View::Icons);
    assert_eq!(f.facts().manual, Some(true));
    f.go(&at("Документы"));
    answer(&mut f);
    assert_eq!(f.facts().manual, Some(false));
    f.up();
    answer(&mut f);
    assert_eq!(f.facts().manual, Some(true));
    f.run(Command::Sort(Sort::Name));
    assert_eq!(f.facts().manual, Some(false));
    assert_eq!(f.pan_most(), 0.0);
    assert_eq!(f.pan.at(), 0.0);
}

#[test]
fn moving_a_selection_keeps_the_spacing_and_an_actual_drop_still_moves_files() {
    let mut f = finder(View::Icons, (849.0, 536.0), 146.0);
    pick(&mut f, 0, "Документы", Mods::default());
    pick(&mut f, 0, "Загрузки", Mods { ctrl: true, ..Mods::default() });
    let _ = move_icons(&mut f, "Документы", 111.0, 175.0);
    let (a, b) = (f.cell(0, 0), f.cell(0, 1));
    near(b.x - a.x, 112.0, 0.001);
    near(a.y, b.y, 0.001);
    near(a.y - f.cell(0, 2).y, 175.0, 0.001);
    pick(&mut f, 0, "Загрузки", Mods::default());
    f.key(Key::Up, Mods::default());
    assert_eq!(f.chosen()[0].name, "Музыка");
    let (a, b) = (cell(&f, 0, "Музыка"), cell(&f, 0, "Документы"));
    let acts = move_icons(&mut f, "Музыка", b.x - a.x, b.y - a.y);
    assert!(acts.contains(&Act::Do(Job::Move { files: vec![at("Музыка")], into: at("Документы") })));
    assert!(!acts.iter().any(|a| matches!(a, Act::Arrange(_))));
}

#[test]
fn the_latest_icon_is_on_top_and_only_personal_positions_are_saved() {
    let mut f = finder(View::Icons, (849.0, 512.0), 146.0);
    let _ = move_icons(&mut f, "Документы", 220.0, 175.0);
    let _ = move_icons(&mut f, "Музыка", 39.0, 210.0);
    let (a, b) = (f.cell(0, 0), f.cell(0, 2));
    assert!(matches!(f.spot(a.cx() + 24.0, a.cy() + 9.0), Spot::File(_, 2, _)));
    let mut fresh = finder(View::Icons, (859.0, 512.0), 146.0);
    let text = f.layouts.text();
    assert!(text.contains("Музыка") && !text.contains("Загрузки"));
    let data = if cfg!(windows) { Arc::new(Layouts::parse(&text)) } else { f.layouts.clone() };
    fresh.set_layouts(data);
    assert_eq!(fresh.cell(0, 2), b);
    assert_eq!(fresh.cell(0, 0), a);
    let _ = picture(&mut fresh, 1.25);
    fresh.key(Key::Char('f'), Mods { ctrl: true, ..Mods::default() });
    fresh.letter('м');
    assert_eq!(fresh.facts().manual, None);
    fresh.key(Key::Escape, Mods::default());
    assert_eq!(fresh.facts().manual, Some(true));
}
