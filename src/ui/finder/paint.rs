//! How the window is drawn. The sidebar and the part next to it are two scenes of their own; each is only drawn again
//! when something on it has changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod drives;

use super::super::lights;
use super::draw::{Corners, Labels, Scene, line_width, on};
use super::entry::{Icon, Sort};
use super::input::{Spot, Tool};
use super::*;
use crate::gfx::canvas::{Canvas, Rgba, Shape};
use crate::gfx::glass::{Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};

/// Width of the search field once it is open.
pub(super) const SEARCH: f32 = 210.0;
/// How much further to the right a folder inside of another one stands in the list.
pub(super) const STEP_IN: f32 = 16.0;
/// How far the files under the bar with the buttons shine through at its lower edge.
const HAZE: f32 = 12.0;
/// How much there is of files that are hidden or about to be moved.
const PALE: f32 = 0.36;

/// The shadow of the window in front, which stands higher above the others, and of one behind it: how far it is blurred,
/// how far down it lies and how dark it is.
pub const SHADOW: (f32, f32, f32) = (29.0, 16.0, 0.30);
const SHADOW_BACK: (f32, f32, f32) = (14.0, 6.0, 0.22);

/// The glass of the sidebar. It follows two frames: over black it is a little lighter than that, over a purple wallpaper
/// it takes on its colour (see the tests).
pub fn glass(dark: bool) -> Glass {
    Glass {
        bend: 10.0,
        depth: 8.0,
        saturation: if dark { 1.85 } else { 0.45 },
        range: if dark { (0.063, 0.30) } else { (0.945, 0.975) },
        body: 0.93,
        limit: 1.0,
        rim: if dark { 0.24 } else { 0.8 },
        shadow: if dark { 0.10 } else { 0.05 },
        shadow_blur: 5.0,
        shadow_y: 1.0,
    }
}

struct Colours {
    body: Rgba,
    ink: Rgba,
    soft: Rgba,
    faint: Rgba,
    line: Rgba,
    stripe: Rgba,
    place: Rgba,
    accent: Rgba,
    /// Chosen, but without the keyboard.
    calm: Rgba,
    /// Letters of a name that is selected while it is being changed.
    mark: Rgba,
}

fn grid_background(dark: bool, index: u8) -> Rgba {
    let palette = if dark {
        [0x1b1b1c, 0x182535, 0x1a2c28, 0x30251e, 0x282338]
    } else {
        [0xffffff, 0xe7f2ff, 0xe3f6ed, 0xfff0df, 0xefe9fc]
    };
    Rgba::hex(palette.get(index as usize).copied().unwrap_or(palette[0]))
}

impl Colours {
    fn new(dark: bool) -> Colours {
        let on = |a: f32| if dark { Rgba::WHITE.alpha(a) } else { Rgba::BLACK.alpha(a) };
        Colours {
            body: grid_background(dark, 0),
            ink: on(0.90),
            soft: on(0.58),
            faint: on(0.52),
            line: on(if dark { 0.15 } else { 0.10 }),
            stripe: on(if dark { 0.036 } else { 0.045 }),
            place: on(if dark { 0.075 } else { 0.055 }),
            accent: Rgba::hex(if dark { 0x0250ce } else { 0x0358da }),
            calm: on(0.15),
            mark: Rgba::hex(if dark { 0x3f638b } else { 0xb3d7ff }),
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    k: f32,
    size: (i32, i32),
    labels: Labels,
    /// Icons in exactly the size they are drawn in, and in which picture of the window each was last seen.
    sprites: HashMap<(Icon, i32), (Arc<Canvas>, u32)>,
    sprite_bytes: usize,
    now: u32,
    missing: Vec<Icon>,
    /// The picture of the preview, for a file and a size.
    photo: Option<(PathBuf, i32, i32, Arc<Canvas>)>,
    /// The parts of the path at the lower edge.
    pub crumbs: Vec<(PathBuf, Rect)>,
    /// A column that is to become as wide as its longest name.
    pub fit: Option<usize>,
    /// The sidebar without its rows, and the soft shadows of the capsules on a light bar.
    glass: Option<Arc<Canvas>>,
    shades: HashMap<(i32, i32), Arc<Canvas>>,
    scene: Scene,
    corners: Corners,
    rim: Rim,
    rename: Option<TextPlace>,
    search: Option<TextPlace>,
    address: Option<TextPlace>,
}

impl Cache {
    pub fn forget_where(&mut self, forget: impl Fn(&Icon) -> bool) {
        self.sprites.retain(|(icon, _), (c, _)| {
            if forget(icon) {
                self.sprite_bytes -= std::mem::size_of_val(c.px.as_slice());
                return false;
            }
            true
        });
    }

    /// Keep a full viewport even at high DPI. Trim older pictures once per frame under
    /// pressure, never once per icon. Resizing a grid must not retain every previous size.
    fn trim(&mut self, f: &mut Finder) {
        const MIB: usize = 1024 * 1024;
        if self.sprite_bytes > 32 * MIB || self.sprites.len() > 2000 {
            self.sprites.retain(|_, (c, seen)| {
                if *seen != self.now {
                    self.sprite_bytes -= std::mem::size_of_val(c.px.as_slice());
                    return false;
                }
                true
            });
        }
        if f.icon_bytes > 64 * MIB || f.icons.len() > 800 {
            let visible: HashSet<_> = self.sprites.iter().filter(|(_, s)| s.1 == self.now).map(|(k, _)| &k.0).collect();
            f.icons.retain(|icon, b| {
                if !visible.contains(icon) {
                    f.icon_bytes -= b.pixel_bytes();
                    return false;
                }
                true
            });
            // A visible sprite should always have a source for the drag image and the next DPI.
            self.forget_where(|i| !f.icons.contains_key(i));
        }
    }

    pub fn forget_photo(&mut self) {
        self.photo = None;
    }

    /// The two preview layouts share the same single scaled picture.
    fn photo(&mut self, e: &Entry, bitmap: &Bitmap, bounds: (f32, f32), limit: f32) -> &Arc<Canvas> {
        let l = bitmap.full();
        let fit = (bounds.0 / l.w as f32).min(bounds.1 / l.h as f32).min(limit);
        let (w, h) = ((l.w as f32 * fit).round().max(1.0) as i32, (l.h as f32 * fit).round().max(1.0) as i32);
        if !self.photo.as_ref().is_some_and(|(p, pw, ph, _)| (p, *pw, *ph) == (&e.path, w, h)) {
            self.photo = Some((e.path.clone(), w, h, Arc::new(scaled(bitmap, w, h))));
        }
        &self.photo.as_ref().unwrap().3
    }

    pub fn forget_words(&mut self) {
        self.labels = Labels::default();
    }

    /// Writes within `max` and returns the width it took.
    #[allow(clippy::too_many_arguments)]
    fn say(&mut self, c: &mut Scene, text: &mut Text, s: &str, size: f32, weight: Weight, x: f32, cy: f32, max: f32, color: Rgba) -> f32 {
        if max <= 1.0 {
            return 0.0;
        }
        let line = self.labels.fit(text, s, size * self.k, weight, max);
        c.words(&line, x, cy, color);
        line.width
    }

    fn icon(&mut self, f: &Finder, c: &mut Scene, icon: &Icon, (cx, cy): (f32, f32), side: f32, opacity: f32) {
        let px = (side * self.k).round() as i32;
        use std::collections::hash_map::Entry as Slot;
        let (s, seen) = match self.sprites.entry((icon.clone(), px)) {
            Slot::Occupied(slot) => slot.into_mut(),
            Slot::Vacant(slot) => {
                let Some(b) = f.icons.get(icon) else {
                    self.missing.push(icon.clone());
                    return;
                };
                let sprite = Arc::new(scaled(b, px, px));
                self.sprite_bytes += std::mem::size_of_val(sprite.px.as_slice());
                slot.insert((sprite, self.now))
            }
        };
        *seen = self.now;
        c.stamp(s, (cx - s.w as f32 * 0.5).round() as i32, (cy - s.h as f32 * 0.5).round() as i32, opacity);
    }
}

/// A picture made to fit into a box.
fn scaled(b: &Bitmap, w: i32, h: i32) -> Canvas {
    let l = b.full();
    let k = (w as f32 / l.w as f32).min(h as f32 / l.h as f32);
    let (pw, ph) = ((l.w as f32 * k).round().max(1.0), (l.h as f32 * k).round().max(1.0));
    let mut c = Canvas::new(pw as i32, ph as i32);
    c.image(Rect::new(0.0, 0.0, pw, ph), b, 1.0, 0.0);
    c
}

/// The corners of the window: how much of a pixel belongs to it, and how much of the thin line around it is there.
#[derive(Default)]
struct Rim {
    key: (u32, bool, u32),
    reach: i32,
    parts: Vec<(f32, f32)>,
}

impl Rim {
    fn prepare(&mut self, k: f32, dark: bool, round: f32) {
        if self.key == (k.to_bits(), dark, round.to_bits()) {
            return;
        }
        let reach = (round * 1.28 * k).ceil() as i32 + 1;
        let (side, width) = (reach as f32 * 4.0, line_width(k));
        let shape = Shape::new(Rect::new(0.0, 0.0, side, side), round * k);
        self.parts = (0..reach * reach)
            .map(|i| {
                let (d, ..) = shape.at((i % reach) as f32 + 0.5, (i / reach) as f32 + 0.5);
                ((0.5 - d).clamp(0.0, 1.0), (d + width + 0.5).clamp(0.0, 1.0))
            })
            .collect();
        (self.key, self.reach) = ((k.to_bits(), dark, round.to_bits()), reach);
    }

    /// Cuts the corners off and draws the line, in the part of the window from column `x0` to `x1`.
    fn finish(&self, px: &mut [[u8; 4]], stride: i32, first: i32, (w, h): (i32, i32), (x0, x1): (i32, i32), line: Rgba) {
        // In full screen it ends where the display does.
        if f32::from_bits(self.key.2) <= 0.0 {
            return;
        }
        let r = self.reach.min(w / 2).min(h / 2);
        let v = line.0 * 255.0;
        let dab = |p: &mut [u8; 4], ring: f32, cover: f32| {
            let a = ring * line.3;
            *p = std::array::from_fn(|i| ((p[i] as f32 + (if i == 3 { 255.0 } else { v } - p[i] as f32) * a) * cover + 0.5) as u8);
        };
        let thick = line_width(f32::from_bits(self.key.0)) as i32;
        for (i, row) in px.chunks_mut(stride as usize).enumerate() {
            let y = first + i as i32;
            let from_end = y.min(h - 1 - y);
            let parts = (from_end < r).then(|| &self.parts[(from_end * self.reach) as usize..][..r as usize]);
            for i in 0..if parts.is_some() { r } else { thick } {
                let (cover, ring) = parts.map_or((1.0, 1.0), |p| p[i as usize]);
                if ring > 0.0 || cover < 1.0 {
                    for x in [i, w - 1 - i] {
                        if (x0..x1).contains(&x) {
                            dab(&mut row[x as usize], ring, cover);
                        }
                    }
                }
            }
            if from_end < thick {
                let (a, b) = (r.max(x0), (w - r).min(x1));
                row[a as usize..b.max(a) as usize].iter_mut().for_each(|p| dab(p, 1.0, 1.0));
            }
        }
    }
}

/// The shadow around the window. It is drawn once, in a small size, and then drawn out to the size of any window.
pub struct Shade {
    tile: Canvas,
    /// From the end of the shadow to where it is the same all along the edge.
    pub corner: i32,
    /// How far it reaches beyond the window, in pixels.
    pub margin: i32,
}

impl Shade {
    pub fn new(k: f32, active: bool) -> Shade {
        let (blur, dy, strength) = if active { SHADOW } else { SHADOW_BACK };
        let margin = ((blur * 1.5 + dy) * k).ceil() as i32;
        let corner = margin + ((RADIUS * 1.5 + blur * 2.0 + dy) * k).ceil() as i32;
        let side = 2 * corner + 1;
        let mut tile = Canvas::new(side, side);
        let r = Rect::new(margin as f32, margin as f32, (side - 2 * margin) as f32, (side - 2 * margin) as f32);
        tile.shadow(r, RADIUS * k, blur * k, dy * k, strength);
        Shade { tile, corner, margin }
    }

    /// Fills pixels that reach beyond the window by the margin on every side.
    pub fn paint(&self, c: &mut Surface) {
        self.repaint(c, None);
    }

    /// The area above and to the left of both moving edges stays intact across a resize.
    /// Pass the old dimensions including margins only when the backing pixels are still there.
    pub fn repaint(&self, c: &mut Surface, old: Option<(i32, i32)>) {
        let (n, t, w, h) = (self.corner, self.tile.w, c.w, c.h);
        let edge = |a: i32, b: i32| if a == b { b } else { (a.min(b) - n).max(0) };
        let (x0, y0) = old.map_or((0, 0), |(a, b)| (edge(a, w) as usize, edge(b, h)));
        let (left, right) = (n.min(w / 2) as usize, (w - n.min(w - w / 2)) as usize);
        let (top, bottom) = (n.min(h / 2), h - n.min(h - h / 2));
        let stride = c.stride;
        let begin = if x0 == w as usize { y0 } else { 0 };
        let rows = |px: &mut [[u8; 4]], start_y: i32, end_y: i32| {
            for y in begin.max(start_y)..end_y {
                let from = if y < top { y } else if y >= bottom { t - (h - y) } else { n };
                let src = &self.tile.px[(from * t) as usize..][..t as usize];
                let row = &mut px[(y - start_y) as usize * stride as usize..][..w as usize];
                let x = if y < y0 { x0 } else { 0 };
                if x < left {
                    row[x..left].copy_from_slice(&src[x..left]);
                }
                if x < right {
                    let mid = &mut row[left.max(x)..right];
                    let pixel = src[n as usize];
                    if pixel == [0; 4] { mid.fill([0; 4]); } else { mid.fill(pixel); }
                }
                let start = x.max(right);
                row[start..].copy_from_slice(&src[t as usize - (w as usize - start)..]);
            }
        };
        // A full 4K shadow writes over 32 MiB. Keep small windows and the
        // narrow strips of a resize on the calling thread.
        let parts = (w.saturating_mul(h) / 750_000).min(8);
        if old.is_none() && parts > 1
            && let Some(area) = c.px.get_mut(..(stride as usize).saturating_mul(h as usize))
        {
            crate::gfx::canvas::draw_rows(area, stride, parts, |i| h * i / parts,
                |band, y| rows(band.px, y, y + band.h));
        } else {
            rows(c.px, 0, h);
        }
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Finder {
    // ---- where the buttons are

    pub(super) fn head_rects(&self) -> Vec<(Sort, Rect)> {
        let b = self.body();
        let names = [Sort::Changed, Sort::Size, Sort::Kind];
        let mut n = 3;
        while n > 0 && b.w - self.widths[..n].iter().sum::<f32>() < 190.0 {
            n -= 1;
        }
        let first = b.w - ROW_SIDE - self.widths[..n].iter().sum::<f32>();
        let y = self.top();
        let mut all = vec![(Sort::Name, Rect::new(b.x, y, first, HEAD))];
        let mut x = b.x + first;
        for (name, w) in names.into_iter().zip(self.widths).take(n) {
            all.push((name, Rect::new(x, y, w, HEAD)));
            x += w;
        }
        all
    }

    /// The glass capsules on the bar: one for the way back, the views, the order, three buttons and the search.
    fn capsules(&self) -> [Rect; 5] {
        let at = |x: f32, w: f32| Rect::new(x, LIGHTS.1 - BUTTON * 0.5, w, BUTTON);
        let nav = at((self.left() + 8.5).max(94.0), 72.0);
        let search = mix(BUTTON, SEARCH, self.search.width.value);
        let search = at(self.prefs.size.0 - 8.0 - search, search);
        let three = mix(109.0, BUTTON, self.fold.value());
        let three = at(search.x - 18.0 - three, three);
        let order = at(three.x - 17.0 - 48.5, 48.5);
        let views = if self.room() >= 700.0 { 4.0 * BUTTON } else { 47.5 };
        [nav, at(order.x - 17.0 - views, views), order, three, search]
    }

    pub(super) fn tools(&self) -> Vec<(Tool, Rect)> {
        if !self.prefs.toolbar && !self.search.open {
            return Vec::new();
        }
        let [nav, views, order, three, search] = self.capsules();
        let part = |r: Rect, i: usize, n: usize| Rect::new(r.x + r.w / n as f32 * i as f32, r.y, r.w / n as f32, r.h);
        let mut all = vec![(Tool::Back, part(nav, 0, 2)), (Tool::Forward, part(nav, 1, 2))];
        if self.on_computer() {
            if search.x > nav.right() + 6.0 { all.push((Tool::Refresh, search)); }
            return all;
        }
        if views.w > 60.0 {
            all.extend([View::Icons, View::List, View::Columns, View::Gallery].iter().enumerate().map(|(i, v)| (Tool::Show(*v), part(views, i, 4))));
        } else {
            all.push((Tool::Views, views));
        }
        all.push((Tool::Sort, order));
        if self.fold.value() > 0.5 {
            all.push((Tool::Rest, three));
        } else {
            all.extend([Tool::NewFolder, Tool::Look, Tool::More].iter().enumerate().map(|(i, t)| (*t, part(three, i, 3))));
        }
        if self.search.open && !self.search.field.is_empty() {
            all.push((Tool::Clear, Rect::new(search.right() - 30.0, search.y, 30.0, search.h)));
        }
        all.push((Tool::Search, if self.search.open { Rect::new(search.x, search.y, 32.0, search.h) } else { search }));
        // On a very narrow window the search takes the place of the rest.
        all.retain(|(tool, r)| matches!(tool, Tool::Back | Tool::Forward) || r.x > nav.right() + 6.0);
        all
    }

    // ---- drawing

    /// Draws what has changed into the pixels of the window and returns which part that was: left, top, right, bottom.
    /// `origin` is where the window lies on the picture the glass was made from, `k` the pixels to a point.
    pub fn paint(&mut self, s: &mut Surface, text: &mut Text, pane: &Pane, origin: (f32, f32), k: f32) -> Option<(i32, i32, i32, i32)> {
        let mut d = std::mem::take(&mut self.dirty);
        let mut b = std::mem::take(&mut self.brush);
        if (b.size, b.k) != ((s.w, s.h), k) {
            d.all = true;
            d.glass |= b.k != k;
            (b.size, b.k) = ((s.w, s.h), k);
        }
        if !(d.all || d.side || d.glass || d.main || d.tools || d.lights || d.part.is_some()) {
            self.brush = b;
            return None;
        }
        // The panel crosses both layers. Restore the image underneath before blending it again.
        d.all |= self.options.is_some();
        if let Some(f) = b.fit.take() {
            self.fit_column(f, &mut b, text);
        }
        b.missing.clear();
        b.now = b.now.wrapping_add(1);
        b.rim.prepare(k, self.dark, self.round);
        let (left, whole) = ((self.left() * k).round() as i32, ((INSET + self.side_width()) * k).round() as i32);
        let line = if self.dark { Rgba::WHITE.alpha(0.19) } else { Rgba::BLACK.alpha(0.10) };
        let (size, stride) = ((s.w, s.h), s.stride);
        let mut scene = std::mem::take(&mut b.scene);
        let mut done: Option<(i32, i32, i32, i32)> = None;
        if left > 0 && (d.all || d.side || d.glass || d.lights) {
            // While the sidebar slides away it only stands further to the left.
            scene.begin(left - whole, (0, 0, left, s.h));
            self.paint_side(&mut b, &mut scene, text, pane, origin, (whole, s.h), d.glass);
            self.paint_lights(&mut b, &mut scene, (whole - left) as f32);
            scene.draw(s, &|px, y| b.rim.finish(px, stride, y, size, (0, left), line));
            done = Some((0, 0, left, s.h));
        }
        let whole_main = d.all || d.main || d.tools || (d.lights && left == 0);
        if whole_main || d.part.is_some() {
            let part = d.part.filter(|_| !whole_main).map_or((left, 0, s.w, s.h), |r| {
                let r = r.scale(k);
                ((r.x.floor() as i32).clamp(left, s.w), (r.y.round() as i32).clamp(0, s.h),
                    (r.right().ceil() as i32).clamp(left, s.w), (r.bottom().round() as i32).clamp(0, s.h))
            });
            scene.begin(left, part);
            self.paint_main(&mut b, &mut scene, text, (s.w - left, s.h));
            self.paint_lights(&mut b, &mut scene, -left as f32);
            scene.draw(s, &|px, y| b.rim.finish(px, stride, y, size, (part.0, part.2), line));
            done = Some(done.map_or(part, |d| (d.0, 0, part.2, d.3)));
        }
        if let Some(focus) = self.options {
            let r = self.options_rect().grow(12.0).scale(k);
            scene.begin(0, (0, r.y.floor() as i32, (r.right().ceil() as i32).min(s.w), (r.bottom().ceil() as i32).min(s.h)));
            self.paint_options(&mut b, &mut scene, text, focus);
            scene.draw(s, &|_, _| {});
        }
        b.scene = scene;
        if let (Some(r), Some(p)) = (&mut self.rename, b.rename.take()) {
            r.place = p;
        }
        if let Some(p) = b.search.take() {
            self.search.place = p;
        }
        if let (Some(a), Some(p)) = (&mut self.address, b.address.take()) {
            a.place = p;
        }
        if whole_main || d.part.is_some() {
            b.trim(self);
        }
        if (whole_main || d.part.is_some()) && !(b.missing.is_empty() && self.asked.is_empty()) {
            // Send a complete replacement set, including any still missing after the last scroll.
            // A sidebar-only frame has no information about the visible files.
            let mut wanted = HashSet::with_capacity(b.missing.len());
            b.missing.retain(|i| wanted.insert(i.clone()));
            if wanted != self.asked {
                self.asked = wanted;
                self.acts.push(Act::Icons(std::mem::take(&mut b.missing)));
            }
        }
        self.brush = b;
        done
    }

    fn fit_column(&mut self, i: usize, b: &mut Cache, text: &mut Text) {
        let Some(list) = self.columns.get(i).and_then(|c| self.list(&c.path)) else { return };
        // The longest names decide, and there is no need to measure all of a large folder for that.
        // Count characters once. A heap of 40 also keeps the original order as the tiebreaker.
        let mut longest = std::collections::BinaryHeap::with_capacity(41);
        for (i, e) in list.iter().enumerate() {
            longest.push((std::cmp::Reverse(e.label.chars().count()), i));
            if longest.len() > 40 {
                longest.pop();
            }
        }
        let widest = longest.into_iter().map(|(_, i)| b.labels.fit(text, &list[i].label, 13.0 * b.k, Weight::Regular, 2000.0 * b.k).width / b.k).fold(0.0, f32::max);
        self.columns[i].width = (widest + 66.0).clamp(COLUMN_LEAST, 600.0).round();
    }

    /// The sidebar without its rows. Glass takes its time, so several processors share the height, and what an old picture
    /// has already is taken from there: a window that gets higher only changes at its lower end.
    fn paint_glass(&self, b: &mut Cache, pane: &Pane, origin: (f32, f32), (w, h): (i32, i32), side: Rect, anew: bool) -> Arc<Canvas> {
        let (k, body) = (b.k, Colours::new(self.dark).body);
        // The old scene has released its references. Reuse its allocation on every move and
        // preserve the unchanged rows in place when only the bottom of the window was pulled.
        let old = match b.glass.take() {
            Some(g) if !anew && (g.w, g.h) == (w, h) => return g,
            g => g.and_then(Arc::into_inner),
        };
        let kept = old.as_ref().filter(|o| !anew && o.w == w).map_or(0, |o| (o.h.min(h) - (60.0 * k) as i32).max(0));
        let mut c = old.unwrap_or_else(|| Canvas::new(w, h));
        (c.w, c.h) = (w, h);
        c.px.resize((w * h) as usize, [0; 4]);
        let part = ((h - kept) / 10 + 1).max(80);
        let parts = ((h - kept + part - 1) / part).max(1);
        crate::gfx::canvas::draw_rows(&mut c.px[(w * kept) as usize..], w, parts, |i| i * part, |band, y| {
            let y = (y + kept) as f32;
            band.px.fill([body.2, body.1, body.0, 1.0].map(|v| (v * 255.0) as u8));
            plate(band, side.scale(k).shift(0.0, -y), SIDE_RADIUS * k, pane, (origin.0, origin.1 + y), k);
        });
        Arc::new(c)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_side(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, pane: &Pane, origin: (f32, f32), (w, h): (i32, i32), anew: bool) {
        let (k, col) = (b.k, Colours::new(self.dark));
        let side = Rect::new(INSET, INSET, self.side_width(), self.prefs.size.1 - 2.0 * INSET);
        let glass = self.paint_glass(b, pane, origin, (w, h), side, anew);
        c.stamp(&glass, 0, 0, 1.0);
        // The rows are written down where they are at rest.
        let slide = INSET + self.side_width() - self.left();
        let ink = if self.active { col.ink } else { col.ink.alpha(0.55) };
        let first = ((self.side_scroll.at() - PLACE_FIRST - HEADING_BEFORE - SECTION_GAP - PLACE) / PLACE) as usize;
        for (i, p) in self.places.iter().enumerate().skip(first) {
            let r = self.place_rect(i).shift(slide, 0.0).scale(k);
            if r.y > h as f32 + HEADING_BEFORE * k {
                break;
            }
            if i == 0 || p.location != self.places[i - 1].location {
                let title = if p.location { t("Места", "Locations") } else { t("Избранное", "Favorites") };
                let y = r.cy() - HEADING_BEFORE * k;
                b.say(c, text, title, 11.0, Weight::SemiBold, (INSET + 15.0) * k, y, side.w * k, col.faint);
            }
            if r.bottom() < 0.0 || r.y > h as f32 {
                continue;
            }
            let taken = self.takes() == Some(&p.path);
            if taken {
                c.pill(r, 8.0 * k, col.accent, &mut b.corners);
            } else if p.path == self.folder() {
                c.pill(r, 8.0 * k, col.place, &mut b.corners);
            }
            let ink = if taken { Rgba::WHITE } else { ink };
            c.sign(p.sign, r.x + 18.5 * k, r.cy(), k, ink);
            b.say(c, text, &p.label, 13.0, Weight::Regular, r.x + 36.0 * k, r.cy(), r.w - 42.0 * k, ink);
        }
        // Rows go out of sight softly under the three buttons and at the lower end.
        let end = side.bottom();
        c.veil(&glass, 0, (0.0, 54.0 * k), 40.0 * k, 54.0 * k);
        c.veil(&glass, 0, ((end - 13.0) * k, h as f32), (end - 5.0) * k, (end - 13.0) * k);
        let most = self.side_most();
        self.paint_bar(b, c, &self.side_scroll, side.h - 24.0, most, Rect::new(side.right() - 10.0, side.y + 12.0, 8.0, side.h - 24.0).scale(k));
        b.glass = Some(glass);
    }

    fn paint_main(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, (w, h): (i32, i32)) {
        let (k, col, left) = (b.k, Colours::new(self.dark), self.left());
        let bg = if !self.on_computer() && self.shape() == View::Icons { grid_background(self.dark, self.prefs.grid.background) } else { col.body };
        c.block(Rect::new(0.0, 0.0, w as f32, h as f32), bg);
        match self.shape() {
            _ if self.on_computer() => c.within(self.body().shift(-left, 0.0).scale(k), |c| self.paint_drives(b, c, text, &col)),
            View::Icons => self.paint_icons(b, c, text, &col),
            View::List => self.paint_list(b, c, text, &col),
            View::Columns => self.paint_columns(b, c, text, &col),
            View::Gallery => self.paint_gallery(b, c, text, &col),
        }
        self.paint_word(b, c, text, &col);
        let body = self.body();
        if let Some(r) = self.band() {
            let r = r.shift(-self.band_offset(), body.y - self.current().scroll.at()).scale(k);
            c.block(r, col.accent.alpha(0.16));
            c.stroke(r, 0.0, line_width(k), col.accent.alpha(0.7));
        }
        if matches!(self.shape(), View::Columns | View::Gallery) || self.free_grid.is_some() {
            let r = self.pan_track();
            let most = self.pan_most();
            self.paint_pan(b, c, r.shift(-left, 0.0), most, k);
        }
        self.paint_foot(b, c, text, &col);
        self.paint_tools(b, c, text, w, &col);
    }

    /// Why there is nothing to see.
    fn paint_word(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let word = match self.lists.get(self.folder()) {
            Some(List::Closed(why)) => why.clone(),
            _ if self.searching() && self.rows.is_empty() && self.search.found.is_some() => t("Ничего не найдено", "Nothing Found").into(),
            _ => return,
        };
        let (k, left) = (b.k, self.left());
        let r = match self.shape() {
            View::Columns => self.column_rects().last().copied().unwrap_or_default(),
            _ => self.body(),
        };
        let r = r.shift(-left, 0.0).scale(k);
        let line = b.labels.fit(text, &word, 13.0 * k, Weight::Regular, r.w - 16.0 * k);
        c.words(&line, r.cx() - line.width * 0.5, r.y + r.h * 0.42, col.soft);
    }

    /// How far a row that is coming in is open, and which one it is.
    fn coming(&self, column: usize) -> (usize, f32) {
        let Some((path, r)) = &self.fresh else { return (usize::MAX, 1.0) };
        self.index_of(column, path).map_or((usize::MAX, 1.0), |i| (i, r.value()))
    }

    /// The plates behind chosen rows. Rows next to each other share one, with thin lines in it.
    fn paint_chosen(&self, b: &mut Cache, c: &mut Scene, rows: &[(Rect, bool)], color: Rgba, inset: f32, k: f32) {
        let mut i = 0;
        while i < rows.len() {
            let n = rows[i..].iter().take_while(|r| r.1).count();
            if n > 0 {
                let (a, z) = (rows[i].0, rows[i + n - 1].0);
                c.pill(Rect::new(a.x, a.y, a.w, z.bottom() - a.y), 6.0 * k, color, &mut b.corners);
                for r in &rows[i + 1..i + n] {
                    c.block(Rect::new(r.0.x + inset, r.0.y.round(), r.0.w - inset - 6.0 * k, line_width(k)), Rgba::WHITE.alpha(0.16));
                }
            }
            i += n.max(1);
        }
    }

    fn opacity(&self, e: &Entry) -> f32 {
        if e.hidden || self.cut.contains(&e.path) { PALE } else { 1.0 }
    }

    /// The icon of an entry; a folder that would take what is carried leans forward.
    fn icon_of(&self, e: &Entry) -> Icon {
        match (&self.lid, &e.icon) {
            (Some((p, r)), Icon::Folder(sign)) if *p == e.path => {
                let step = (r.value() * (art::LEAVES - 1) as f32).round() as u8;
                let icon = Icon::Opening(*sign, step);
                if step > 0 && self.icons.contains_key(&icon) { icon } else { e.icon.clone() }
            }
            _ => e.icon.clone(),
        }
    }

    /// Asks for the pictures of a folder that opens before they are needed.
    fn ask_lid(&self, b: &mut Cache, e: &Entry) {
        if let (Some((p, _)), Icon::Folder(sign)) = (&self.lid, &e.icon)
            && *p == e.path
        {
            b.missing.extend((1..art::LEAVES as u8).map(|i| Icon::Opening(*sign, i)).filter(|i| !self.icons.contains_key(i)));
        }
    }

    /// Only the visible part of the strip requests thumbnails. The large picture comes from
    /// the same background reader as Quick Look and never blocks scrolling or key repeats.
    fn paint_gallery(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        if self.rows.is_empty() {
            return;
        }
        let (k, left, body) = (b.k, self.left(), self.body());
        let (main, details) = self.gallery();
        let main = main.shift(-left, 0.0);
        let folder = self.current();
        let y = main.bottom();
        let first = ((self.pan.at() - ROW_SIDE) / THUMB) as usize;
        let count = (body.w / THUMB).ceil() as usize + 2;
        c.block(Rect::new(0.0, y * k, body.w * k, STRIP * k), col.stripe);
        c.block(Rect::new(0.0, y * k, body.w * k, line_width(k)), col.line);
        for (i, row) in self.rows.iter().enumerate().skip(first).take(count) {
            let e = &row.entry;
            let r = self.cell(self.focus_index(), i).shift(-left, 3.5).scale(k);
            let chosen = folder.chosen.contains(&e.path);
            let taken = self.takes() == Some(&e.path);
            if chosen || taken {
                let colour = if self.active || taken { col.accent } else { col.soft };
                c.pill(r.grow(-3.0 * k), 9.0 * k, colour.alpha(0.13), &mut b.corners);
                c.stroke(r.grow(-3.0 * k), 9.0 * k, 2.0 * k, colour);
            }
            self.ask_lid(b, e);
            b.icon(self, c, &self.icon_of(e), (r.cx(), r.cy()), THUMB - 18.0, self.opacity(e));
            self.tag_dots(b, c, e, (r.right() - 8.0 * k, r.bottom() - 12.0 * k, r.w - 16.0 * k), self.opacity(e));
        }
        self.paint_taker(c, body.shift(-left, 0.0), &folder.path, col, k);
        let [e] = self.chosen() else {
            let hint = if self.chosen().is_empty() {
                t("Выберите объект для просмотра", "Select an item to preview").to_string()
            } else {
                entry::items_text(self.chosen().len())
            };
            let line = b.labels.fit(text, &hint, 14.0 * k, Weight::SemiBold, (body.w - 24.0) * k);
            c.words(&line, (body.w * k - line.width) * 0.5, main.cy() * k, col.soft);
            return;
        };
        let known = self.preview.as_ref().filter(|p| p.path == e.path);
        let space = Rect::new(main.x + 14.0, main.y + 12.0, main.w - 28.0, (main.h - 48.0).max(1.0));
        let (x, cy) = (space.cx() * k, space.cy() * k);
        if let Some(p) = known.filter(|p| !p.lines.is_empty() && space.h > 40.0) {
            let w = (space.h * 0.88).min(space.w);
            let page = Rect::new(space.cx() - w * 0.5, space.y, w, space.h);
            paint_page(b, c, text, page, &p.lines, self.dark);
        } else if let Some((bitmap, photo)) = known.and_then(|p| p.picture.as_ref().map(|s| (s, p.photo))) {
            let sprite = b.photo(e, bitmap, (space.w * k, space.h * k), if photo { 4.0 } else { k });
            c.stamp(sprite, (x - sprite.w as f32 * 0.5).round() as i32, (cy - sprite.h as f32 * 0.5).round() as i32, 1.0);
        } else {
            b.icon(self, c, &self.icon_of(e), (x, cy), space.w.min(space.h).min(192.0), 1.0);
        }
        let caption = (y - 18.0) * k;
        if self.rename.as_ref().is_some_and(|f| f.path == e.path) {
            self.paint_field(b, c, text, (x, caption), None, col);
        } else {
            let line = b.labels.fit(text, &e.label, 13.0 * k, Weight::SemiBold, space.w * k);
            c.words(&line, x - line.width * 0.5, caption, col.ink);
        }
        if let Some(r) = details {
            let r = r.shift(-left, 0.0).scale(k);
            c.block(Rect::new(r.x, r.y + 6.0 * k, line_width(k), r.h - 6.0 * k), col.line);
            let (x, w) = (r.x + 16.0 * k, r.w - 32.0 * k);
            b.say(c, text, t("Информация", "Information"), 13.0, Weight::SemiBold, x, r.y + 22.0 * k, w, col.ink);
            let mut y = r.y + 52.0 * k;
            let mut field = |key: &str, value: &str| {
                if y + 13.0 * k <= r.bottom() {
                    c.block(Rect::new(x, y - 14.0 * k, w, line_width(k)), col.line.alpha(0.7));
                    let used = b.say(c, text, key, 11.0, Weight::Regular, x, y, w * 0.45, col.soft);
                    let line = b.labels.fit(text, value, 11.0 * k, Weight::Regular, w - used - 8.0 * k);
                    c.words(&line, x + w - line.width, y, col.ink);
                    y += 28.0 * k;
                }
            };
            field(t("Тип", "Kind"), &e.kind);
            if !e.folder {
                field(t("Размер", "Size"), &entry::size_text(e.size));
            }
            if let Some(p) = known.filter(|p| !p.facts.is_empty()) {
                for (key, value) in &p.facts {
                    field(key, value);
                }
            } else {
                field(t("Изменён", "Modified"), &e.stamp.text(self.today));
            }
        }
    }

    fn paint_options(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, focus: usize) {
        use options::Control;
        let (k, col) = (b.k, Colours::new(self.dark));
        let panel = self.options_rect().scale(k);
        let blue = Rgba::hex(if self.dark { 0x409cff } else { 0x007aff });
        for i in [8.0, 5.0, 3.0, 1.0] {
            c.pill(panel.shift(0.0, 3.5 * k).grow(i * k), (17.0 + i) * k, Rgba::BLACK.alpha(0.042), &mut b.corners);
        }
        c.pill(panel, 17.0 * k, Rgba::hex(if self.dark { 0x2d2e31 } else { 0xf8f8fb }).alpha(0.99), &mut b.corners);
        c.stroke(panel, 17.0 * k, line_width(k), col.line);
        b.say(c, text, t("Параметры вида", "View Options"), 14.0, Weight::SemiBold, panel.x + 17.0 * k, panel.y + 20.0 * k, panel.w - 56.0 * k, col.ink);
        c.sign(Sign::Clear, panel.right() - 21.0 * k, panel.y + 20.0 * k, 1.1 * k, col.soft);
        for (i, &control) in self.controls().iter().enumerate() {
            let row = self.option_row(i);
            let r = row.scale(k);
            let hover = self.pointer.over == Some(Spot::Setting(i));
            let hit = Rect::new(r.x - 6.0 * k, r.y + k, r.w + 12.0 * k, r.h - 2.0 * k);
            if hover || i == focus {
                c.pill(hit, 7.0 * k, if hover { col.place } else { blue.alpha(0.08) }, &mut b.corners);
            }
            if control == Control::Reset {
                let w = b.labels.fit(text, control.title(), 12.0 * k, Weight::Medium, r.w);
                c.words(&w, r.cx() - w.width * 0.5, r.cy(), blue);
                continue;
            }
            let w = if control.scale().is_some() || control == Control::Sort { 119.0 } else { 222.0 };
            b.say(c, text, control.title(), 12.0, Weight::Regular, r.x, r.cy(), w * k, col.ink);
            let value = control.value(&self.prefs);
            if control == Control::Background {
                for n in 0..options::BACKGROUNDS {
                    let x = options::swatch(row, n) * k;
                    let dot = Rect::new(x - 8.0 * k, r.cy() - 8.0 * k, 16.0 * k, 16.0 * k);
                    c.pill(dot, 8.0 * k, grid_background(self.dark, n), &mut b.corners);
                    c.stroke(dot, 8.0 * k, line_width(k), col.calm);
                    if value == n {
                        c.stroke(dot.grow(2.5 * k), 10.5 * k, 2.0 * k, blue);
                    }
                }
                continue;
            }
            if let Some((min, max, _)) = control.scale() {
                let track = options::track(row).scale(k);
                let fill = track.w * (value.clamp(min, max) - min) as f32 / (max - min) as f32;
                c.pill(track, 2.0 * k, col.calm, &mut b.corners);
                c.pill(Rect::new(track.x, track.y, fill, track.h), 2.0 * k, blue, &mut b.corners);
                let knob = Rect::new(track.x + fill - 7.0 * k, r.cy() - 7.0 * k, 14.0 * k, 14.0 * k);
                c.pill(knob.shift(0.0, k).grow(k), 8.0 * k, Rgba::BLACK.alpha(0.15), &mut b.corners);
                c.pill(knob, 7.0 * k, Rgba::WHITE, &mut b.corners);
                c.stroke(knob, 7.0 * k, line_width(k), Rgba::BLACK.alpha(0.09));
                let n = b.labels.fit(text, &value.to_string(), 12.0 * k, Weight::Medium, 33.0 * k);
                c.words(&n, r.right() - n.width, r.cy(), col.ink);
            } else if control == Control::Sort {
                let pick = Rect::new(r.x + 120.0 * k, r.cy() - 11.0 * k, r.w - 120.0 * k, 22.0 * k);
                c.pill(pick, 6.0 * k, col.place, &mut b.corners);
                c.stroke(pick, 6.0 * k, line_width(k), col.line);
                let order = if self.free_grid.is_some() { t("Вручную", "None") } else { self.prefs.order.by.title() };
                b.say(c, text, order, 12.0, Weight::Regular, pick.x + 8.0 * k, pick.cy(), pick.w - 32.0 * k, col.ink);
                c.sign(Sign::UpDown, pick.right() - 12.0 * k, pick.cy(), k, col.soft);
            } else {
                let switch = Rect::new(r.right() - 31.0 * k, r.cy() - 9.0 * k, 31.0 * k, 18.0 * k);
                c.pill(switch, 9.0 * k, if value != 0 { blue } else { col.calm }, &mut b.corners);
                let x = if value != 0 { switch.right() - 16.0 * k } else { switch.x + 2.0 * k };
                c.pill(Rect::new(x, r.cy() - 7.0 * k, 14.0 * k, 14.0 * k), 7.0 * k, Rgba::WHITE, &mut b.corners);
            }
        }
    }

    /// Each view keeps the colour dots inside the item. On narrow icons their spacing
    /// shrinks instead of covering the label or an adjacent file.
    fn tag_dots(&self, b: &mut Cache, c: &mut Scene, e: &Entry, (end, cy, room): (f32, f32, f32), opacity: f32) -> f32 {
        let bits = self.tags.bits(e);
        if bits == 0 || room < 12.0 * b.k {
            return end;
        }
        let k = b.k;
        let n = bits.count_ones() as f32;
        let gap = ((room - 10.0 * k) / (n - 1.0).max(1.0)).min(6.5 * k);
        let x = end - 5.0 * k - (n - 1.0) * gap;
        let edge = if self.dark { Rgba::BLACK } else { Rgba::WHITE };
        for (i, tag) in Tag::ALL.into_iter().filter(|t| bits & t.bit() != 0).enumerate() {
            let r = Rect::new(x + gap * i as f32 - 4.5 * k, cy - 4.5 * k, 9.0 * k, 9.0 * k);
            c.pill(r.grow(0.9 * k), 5.4 * k, edge.alpha(opacity * 0.85), &mut b.corners);
            c.pill(r, 4.5 * k, tag.colour().alpha(opacity), &mut b.corners);
        }
        x - 10.0 * k
    }

    fn paint_icons(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let (k, left, body) = (b.k, self.left(), self.body());
        let folder = self.current();
        let (n, m) = (self.per_row(), self.metrics());
        let first = ((folder.scroll.at() / m.height) as usize) * n;
        let count = ((body.h + self.top()) / m.height) as usize * n + 2 * n;
        let last = self.columns.len() - 1;
        let mut visible = Vec::new();
        if let Some(grid) = &self.free_grid {
            let top = (folder.scroll.at() - self.top()) / m.height;
            let bottom = (folder.scroll.at() + body.h) / m.height;
            visible.extend_from_slice(grid.between(top, bottom));
            visible.sort_unstable_by_key(|&i| grid.depth(i));
        }
        let start = first.saturating_sub(n);
        let end = if self.free_grid.is_some() { start } else { (start + count).min(self.rows.len()) };
        for i in (start..end).chain(visible) {
            let e = &self.rows[i].entry;
            let r = self.cell(last, i).shift(-left, 0.0);
            if r.right() <= 0.0 || r.x >= body.w { continue; }
            let (icon, caption) = (m.icon(r).scale(k), m.label(r).scale(k));
            let (cx, cy) = (icon.cx().round(), icon.cy().round());
            let taken = self.takes() == Some(&e.path);
            let lit = folder.chosen.contains(&e.path) || taken;
            let pale = self.opacity(e);
            if lit {
                let plate = (m.size + 8.0) * k;
                c.pill(Rect::new(cx - plate * 0.5, cy - plate * 0.5, plate, plate), 6.0 * k, if self.dark { Rgba::WHITE.alpha(0.09) } else { Rgba::BLACK.alpha(0.07) }, &mut b.corners);
            }
            self.ask_lid(b, e);
            b.icon(self, c, &self.icon_of(e), (cx, cy), m.size, pale);
            self.tag_dots(b, c, e, (icon.right(), icon.bottom() - 6.0 * k, icon.w), pale);
            let cy = if m.right { caption.cy() } else { caption.y + (4.0 + m.text * 0.5) * k };
            if self.rename.as_ref().is_some_and(|f| f.path == e.path) {
                let x = if m.right { caption.x } else { cx };
                self.paint_field(b, c, text, (x, cy), m.right.then_some(caption.right()), col);
                continue;
            }
            let (one, two) = if m.right {
                (b.labels.fit(text, &e.label, m.text * k, Weight::Regular, caption.w), None)
            } else {
                b.labels.wrap(text, &e.label, m.text * k, Weight::Regular, caption.w)
            };
            let ink = if lit && self.active { Rgba::WHITE } else { col.ink.alpha(pale) };
            let step = (m.text + 3.0) * k;
            if lit {
                let w = one.width.max(two.as_ref().map_or(0.0, |l| l.width)) + 10.0 * k;
                let height = (m.text + 5.0) * k;
                let h = height + if two.is_some() { step } else { 0.0 };
                let x = if m.right { caption.x - 5.0 * k } else { cx - w * 0.5 };
                c.pill(Rect::new(x, cy - height * 0.5, w, h), 4.5 * k, if self.active { col.accent } else { col.calm }, &mut b.corners);
            }
            c.words(&one, if m.right { caption.x } else { cx - one.width * 0.5 }, cy, ink);
            if let Some(l) = two {
                c.words(&l, cx - l.width * 0.5, cy + step, ink);
            }
        }
        let most = self.scroll_most(last);
        self.paint_bar(b, c, &folder.scroll, body.h, most, self.track(last).shift(-left, 0.0).scale(k));
        self.paint_taker(c, body.shift(-left, 0.0), &folder.path, col, k);
    }

    /// A line around a folder that would take what is carried over its free room.
    fn paint_taker(&self, c: &mut Scene, r: Rect, path: &Path, col: &Colours, k: f32) {
        if self.takes() == Some(path) {
            c.stroke(r.grow(-3.0).scale(k), 8.0 * k, 2.0 * k, col.accent);
        }
    }

    fn paint_list(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let (k, left, body) = (b.k, self.left(), self.body());
        let last = self.columns.len() - 1;
        let folder = &self.columns[last];
        let heads: Vec<(Sort, Rect)> = self.head_rects().into_iter().map(|(s, r)| (s, r.shift(-left, 0.0).scale(k))).collect();
        let first = (folder.scroll.at() / ROW) as usize;
        let count = (body.h / ROW) as usize + 3;
        let (new, grown) = self.coming(last);
        let row_rect = |i: usize| {
            let mut r = self.cell(last, i).shift(-left, 0.0).scale(k);
            if i > new {
                r.y -= r.h * (1.0 - grown);
            } else if i == new {
                r.h *= grown;
            }
            r
        };
        for i in (first..first + count).filter(|i| i % 2 == 1) {
            let r = self.cell(last, i).shift(-left, 0.0).scale(k);
            c.pill(r, 6.0 * k, col.stripe, &mut b.corners);
        }
        let shown: Vec<usize> = (first..(first + count).min(self.rows.len())).collect();
        let lit = |i: usize| folder.chosen.contains(&self.rows[i].entry.path);
        let plates: Vec<(Rect, bool)> = shown.iter().map(|i| (row_rect(*i), lit(*i))).collect();
        self.paint_chosen(b, c, &plates, if self.active { col.accent } else { col.calm }, 37.0 * k, k);
        for i in shown {
            let (e, depth, r) = (&self.rows[i].entry, self.rows[i].depth as f32, row_rect(i));
            let taken = self.takes() == Some(&e.path);
            if taken {
                c.pill(r, 6.0 * k, col.accent, &mut b.corners);
            }
            let bright = (lit(i) && self.active) || taken;
            let pale = self.opacity(e) * if i == new { grown } else { 1.0 };
            let (ink, soft) = if bright { (Rgba::WHITE, Rgba::WHITE.alpha(0.76)) } else { (col.ink, col.soft) };
            let (ink, soft) = (ink.alpha(pale), soft.alpha(pale));
            let x = r.x + depth * STEP_IN * k;
            if e.folder && !self.searching() {
                let open = self.unfolded.contains(&e.path);
                c.sign(if open { Sign::Down } else { Sign::Opens }, x + 8.5 * k, r.cy(), k, soft);
            }
            self.ask_lid(b, e);
            b.icon(self, c, &self.icon_of(e), (x + 24.0 * k, r.cy()), 16.0, pale);
            let start = x + 37.0 * k;
            let end = heads[0].1.right() - 10.0 * k;
            let end = self.tag_dots(b, c, e, (end, r.cy(), end - start - 34.0 * k), pale);
            if self.rename.as_ref().is_some_and(|f| f.path == e.path) {
                self.paint_field(b, c, text, (start, r.cy()), Some(end), col);
            } else {
                b.say(c, text, &e.label, 13.0, Weight::Regular, start, r.cy(), end - start, ink);
            }
            for (s, h) in &heads[1..] {
                let (x, room) = (h.x + 7.5 * k, h.w - 14.0 * k);
                match s {
                    Sort::Size => {
                        let words = if e.folder { "—".to_string() } else { entry::size_text(e.size) };
                        let line = b.labels.fit(text, &words, 13.0 * k, Weight::Regular, room);
                        c.words(&line, h.right() - 6.5 * k - line.width, r.cy(), soft);
                    }
                    Sort::Kind => {
                        b.say(c, text, &e.kind, 13.0, Weight::Regular, x, r.cy(), room, soft);
                    }
                    _ => {
                        b.say(c, text, &e.stamp.text(self.today), 13.0, Weight::Regular, x, r.cy(), room, soft);
                    }
                }
            }
        }
        let most = self.scroll_most(last);
        self.paint_bar(b, c, &folder.scroll, body.h, most, self.track(last).shift(-left, 0.0).scale(k));
        self.paint_taker(c, body.shift(-left, 0.0), &folder.path, col, k);
    }

    fn paint_columns(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let (k, left, body) = (b.k, self.left(), self.body());
        for (n, area) in self.column_rects().into_iter().enumerate() {
            let folder = &self.columns[n];
            let area = area.shift(-left, 0.0);
            if area.right() < 0.0 || area.x > body.w {
                continue;
            }
            // What is written in a column that begins to the left of the picture is cut there anyway.
            c.block(Rect::new(area.right() * k - line_width(k), 0.0, line_width(k), body.bottom() * k), col.line);
            let Some(list) = self.list(&folder.path) else { continue };
            let first = (folder.scroll.at() / LINE) as usize;
            let count = (body.h / LINE) as usize + 3;
            // The files under the bar with the buttons shine through a little.
            let above = first.saturating_sub((self.top() / LINE) as usize + 1);
            let (new, grown) = self.coming(n);
            let row_rect = |i: usize| {
                let mut r = self.cell(n, i).shift(-left, 0.0).scale(k);
                if i > new {
                    r.y -= r.h * (1.0 - grown);
                } else if i == new {
                    r.h *= grown;
                }
                r
            };
            let shown: Vec<usize> = (above..(first + count).min(list.len())).collect();
            let plates: Vec<(Rect, bool)> = shown.iter().map(|i| (row_rect(*i), folder.chosen.contains(&list[*i].path))).collect();
            let front = n == self.at && self.active;
            self.paint_chosen(b, c, &plates, if front { col.accent } else { col.calm }, 27.0 * k, k);
            for i in shown {
                let (e, r) = (&list[i], row_rect(i));
                let taken = self.takes() == Some(&e.path);
                if taken {
                    c.pill(r, 6.0 * k, col.accent, &mut b.corners);
                }
                let bright = (front && folder.chosen.contains(&e.path)) || taken;
                let pale = self.opacity(e) * if i == new { grown } else { 1.0 };
                let ink = if bright { Rgba::WHITE } else { col.ink }.alpha(pale);
                self.ask_lid(b, e);
                b.icon(self, c, &self.icon_of(e), (r.x + 14.0 * k, r.cy()), 16.0, pale);
                let (start, end) = (r.x + 27.0 * k, r.right() - if e.folder { 20.0 } else { 6.0 } * k);
                let end = self.tag_dots(b, c, e, (end, r.cy(), end - start - 34.0 * k), pale);
                if self.rename.as_ref().is_some_and(|f| f.path == e.path) {
                    self.paint_field(b, c, text, (start, r.cy()), Some(end), col);
                } else {
                    b.say(c, text, &e.label, 13.0, Weight::Regular, start, r.cy(), end - start, ink);
                }
                if e.folder {
                    c.sign(Sign::Opens, r.right() - 9.0 * k, r.cy(), k, if bright { ink } else { col.faint });
                }
            }
            let most = self.scroll_most(n);
            self.paint_bar(b, c, &folder.scroll, body.h, most, self.track(n).shift(-left, 0.0).scale(k));
            self.paint_taker(c, area, &folder.path, col, k);
        }
        if let (Some(r), Some(e)) = (self.preview_rect(), self.previewing()) {
            self.paint_preview(b, c, text, r.shift(-left, 0.0), &e, col);
        }
    }

    /// The last column: what is in the file, its name and what is known about it.
    fn paint_preview(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, r: Rect, e: &Entry, col: &Colours) {
        let k = b.k;
        let known = self.preview.as_ref().filter(|p| p.path == e.path);
        let (cx, side) = (r.cx() * k, (r.w - 48.0).min(r.h * 0.46).clamp(64.0, 420.0));
        let mut y = r.y + 14.0;
        let picture = known.and_then(|p| p.picture.as_ref().map(|b| (b, p.photo)));
        if let Some(p) = known.filter(|p| !p.lines.is_empty()) {
            let page = Rect::new(r.cx() - side * 0.5, y, side, side);
            paint_page(b, c, text, page, &p.lines, self.dark);
            y += side;
        } else if let Some((bitmap, photo)) = picture {
            let s = b.photo(e, bitmap, (side * k, side * k), if photo { 4.0 } else { 0.5 * k });
            let top = y * k + if photo { 0.0 } else { 12.0 * k };
            c.stamp(s, (cx - s.w as f32 * 0.5).round() as i32, top.round() as i32, 1.0);
            y = (top + s.h as f32) / k;
        } else {
            b.icon(self, c, &e.icon, (cx, (y + side.min(128.0) * 0.5) * k), side.min(128.0), 1.0);
            y += side.min(128.0);
        }
        y += 22.0;
        let (x, room) = ((r.x + 18.0) * k, (r.w - 36.0) * k);
        let mut centred = |b: &mut Cache, c: &mut Scene, s: &str, size: f32, w: Weight, y: f32, ink: Rgba| {
            let line = b.labels.fit(text, s, size * k, w, room);
            c.words(&line, cx - line.width * 0.5, y * k, ink);
        };
        centred(b, c, &e.label, 13.0, Weight::SemiBold, y, col.ink);
        centred(b, c, &format!("{} — {}", e.kind, entry::size_text(e.size)), 11.0, Weight::Regular, y + 17.0, col.soft);
        y += 46.0;
        let Some(p) = known.filter(|p| !p.facts.is_empty()) else { return };
        b.say(c, text, t("Информация", "Information"), 11.0, Weight::SemiBold, x, y * k, room, col.ink);
        for (name, value) in &p.facts {
            y += 21.0;
            c.block(Rect::new(x, (y - 10.5) * k, room, line_width(k)), col.line.alpha(0.7));
            let w = b.say(c, text, name, 11.0, Weight::Regular, x, y * k, room * 0.5, col.soft);
            let line = b.labels.fit(text, value, 11.0 * k, Weight::Regular, room - w - 10.0 * k);
            c.words(&line, x + room - line.width, y * k, col.ink);
        }
    }

    /// A name while it is being changed: a light field that is as wide as what is in it (scenes 229 to 233). Without
    /// `end` the field is centred on the point, otherwise its text begins there.
    fn paint_field(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, (x, cy): (f32, f32), end: Option<f32>, col: &Colours) {
        let Some(r) = &self.rename else { return };
        let k = b.k;
        let size = if self.shape() == View::Icons { self.metrics().text } else if end.is_some() { 13.0 } else { 12.0 } * k;
        let whole = r.field.text();
        let wide = |text: &mut Text, s: &str| text.line(s, size, Weight::Regular).width;
        let w = wide(text, &whole);
        // A name that is too long is shown from the end, where it is being typed.
        let edge = (self.body().w - 5.0) * k;
        let room = end.map_or_else(|| ((self.metrics().width + 60.0) * k).min(edge - 5.0 * k), |e| e - x);
        let start = if end.is_some() { x } else { (x - w.min(room) * 0.5).min(edge - w.min(room)).max(5.0 * k) };
        b.rename = Some(self.paint_box(b, c, text, &r.field, (start, cy, size), (w.min(room), room), col));
    }

    /// A box with letters that are being typed. It is `wide` pixels wide inside, and its text has that much `room`.
    #[allow(clippy::too_many_arguments)]
    fn paint_box(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, f: &super::field::Field, (start, cy, size): (f32, f32, f32), (wide, room): (f32, f32), col: &Colours) -> TextPlace {
        let k = b.k;
        let field = Rect::new(start - 3.0 * k, cy - 9.0 * k, wide + 6.0 * k, 18.0 * k);
        c.pill(field.grow(2.0 * k), 4.0 * k, Rgba::hex(0x5aa2ff).alpha(0.9), &mut b.corners);
        c.pill(field, 2.5 * k, if self.dark { Rgba::hex(0x1e1e1f) } else { Rgba::WHITE }, &mut b.corners);
        let mut long = |s: &str| text.line(s, size, Weight::Regular).width;
        let (whole, caret) = (long(&f.text()), long(&f.before_caret()));
        let shift = (caret - room + 4.0 * k).max(0.0).min((whole - room).max(0.0));
        c.within(field, |c| self.paint_typed(b, text, c, f, (start - shift, cy, size), col));
        let ends = ends(text, &f.text(), size, k);
        TextPlace { at: Rect::new((start - shift) / k + self.left(), field.y / k, field.w / k, field.h / k), ends }
    }

    /// The letters of a field, what is selected of them, and the caret.
    fn paint_typed(&self, b: &mut Cache, text: &mut Text, c: &mut Scene, field: &super::field::Field, (x, cy, size): (f32, f32, f32), col: &Colours) {
        let (before, chosen, _) = field.parts();
        let k = b.k;
        let a = x + text.line(&before, size, Weight::Regular).width;
        if !chosen.is_empty() {
            let z = x + text.line(&(before + &chosen), size, Weight::Regular).width;
            c.block(Rect::new(a, cy - size * 0.66, z - a, size * 1.32), if self.active { col.mark } else { col.calm });
        }
        let line = b.labels.fit(text, &field.text(), size, Weight::Regular, f32::MAX);
        c.words(&line, x, cy, col.ink);
        if chosen.is_empty() && self.active {
            let at = x + text.line(&field.before_caret(), size, Weight::Regular).width;
            c.block(Rect::new(at - 0.25 * k, cy - size * 0.62, (1.5 * k).max(1.0), size * 1.24), Rgba::hex(0x0a7aff).alpha(field.caret_light()));
        }
    }

    /// The thin bar that tells how far a folder is scrolled. `track` is in pixels.
    fn paint_bar(&self, b: &mut Cache, c: &mut Scene, s: &Scroll, seen: f32, most: f32, track: Rect) {
        let k = b.k;
        let light = s.light();
        if light > 0.0 && most > 0.0 {
            let (start, len) = s.bar(seen, most, track.h / k);
            let w = if s.held { 8.0 } else { 6.0 };
            c.pill(Rect::new(track.right() - (w + 2.5) * k, track.y + start * k, w * k, len * k), w * 0.5 * k, self.bar_colour(light), &mut b.corners);
        }
    }

    fn paint_pan(&self, b: &mut Cache, c: &mut Scene, track: Rect, most: f32, k: f32) {
        let light = self.pan.light();
        if light > 0.0 && most > 0.0 {
            let (start, len) = self.pan.bar(self.body().w, most, track.w);
            c.pill(Rect::new(track.x + start, track.bottom() - 8.5, len, 6.0).scale(k), 3.0 * k, self.bar_colour(light), &mut b.corners);
        }
    }

    fn bar_colour(&self, light: f32) -> Rgba {
        // Frame 130: 144 on a ground of 31.
        if self.dark { Rgba::WHITE.alpha(0.50 * light) } else { Rgba::BLACK.alpha(0.48 * light) }
    }

    fn paint_foot(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let (k, left, body) = (b.k, self.left(), self.body());
        let (h, thin) = (self.prefs.size.1, line_width(k));
        b.crumbs.clear();
        c.block(Rect::new(0.0, body.bottom(), body.w, h).scale(k), col.body);
        let mut y = body.bottom();
        if let Some(a) = &self.address {
            c.block(Rect::new(0.0, y * k, body.w * k, thin), col.line);
            let wide = (body.w - 28.0) * k;
            b.address = Some(self.paint_box(b, c, text, &a.field, (14.0 * k, (y + PATH_BAR * 0.5) * k, 12.0 * k), (wide, wide), col));
            y += PATH_BAR;
        } else if self.prefs.path_bar {
            c.block(Rect::new(0.0, y * k, body.w * k, thin), col.line);
            let cy = (y + PATH_BAR * 0.5) * k;
            let mut way: Vec<PathBuf> = self.folder().ancestors().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).collect();
            way.reverse();
            let one = self.chosen();
            way.extend(one.first().filter(|e| one.len() == 1 && e.path != self.folder()).map(|e| e.path.clone()));
            let names: Vec<String> = way.iter().map(|p| self.name_of(p)).collect();
            // When it gets long, the names in the middle give way first.
            let wide: Vec<f32> = names.iter().map(|n| b.labels.fit(text, n, 11.0 * k, Weight::Regular, 260.0 * k).width / k).collect();
            let fixed = 33.0 * way.len() as f32 + 16.0;
            let over = fixed + wide.iter().sum::<f32>() > body.w;
            let share = ((body.w - fixed - wide.last().copied().unwrap_or(0.0).min(200.0)) / (way.len().max(2) - 1) as f32).max(12.0);
            let mut x = 11.0;
            for (i, (p, name)) in way.into_iter().zip(&names).enumerate() {
                let last = i + 1 == names.len();
                if p.as_os_str() == COMPUTER {
                    c.sign(Sign::Computer, (x + 8.0) * k, cy, 0.75 * k, col.soft);
                } else {
                    let icon = self.icon_for(&p);
                    b.icon(self, c, &icon, ((x + 8.0) * k, cy), 15.0, 1.0);
                }
                let max = if over && !last { share } else { 260.0 };
                let w = b.say(c, text, name, 11.0, Weight::Regular, (x + 19.0) * k, cy, max * k, col.soft) / k;
                b.crumbs.push((p, Rect::new(x + left - 3.0, y + 3.0, w + 25.0, PATH_BAR - 6.0)));
                x += 19.0 + w;
                if !last {
                    c.sign(Sign::Opens, (x + 7.0) * k, cy, k * 0.72, col.soft);
                    x += 14.0;
                }
            }
            y += PATH_BAR;
        }
        if self.prefs.status_bar {
            c.block(Rect::new(0.0, y * k, body.w * k, thin), if self.dark { Rgba::BLACK.alpha(0.6) } else { Rgba::BLACK.alpha(0.07) });
            let line = b.labels.fit(text, &self.status(), 11.0 * k, Weight::Regular, (body.w - 40.0) * k);
            c.words(&line, (body.w * k - line.width) * 0.5, (y + STATUS_BAR * 0.5) * k, col.soft);
        }
    }

    /// The icon for a part of the path.
    fn icon_for(&self, p: &Path) -> Icon {
        if p.parent().is_none() {
            return Icon::Disk;
        }
        let listed = p.parent().and_then(|d| self.list(d)).and_then(|l| l.iter().find(|e| same(&e.path, p)));
        if let Some(e) = listed {
            return e.icon.clone();
        }
        Icon::Folder(self.places.iter().find(|q| q.path == p).map(|q| q.sign))
    }

    fn paint_tools(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, w: i32, col: &Colours) {
        let (k, left, top) = (b.k, self.left(), self.top());
        let list = self.shape() == View::List;
        let end = top + if list { HEAD } else { HAZE };
        let h = (end * k).ceil() as i32;
        if list {
            c.block(Rect::new(0.0, 0.0, w as f32, h as f32), col.body);
            self.paint_heads(b, c, text, w, h, col);
        } else {
            // The files go out of sight towards the buttons.
            let clear = top - TOOLS * 0.45;
            for y in 0..h {
                let near = ((y as f32 / k - clear) / (end - clear)).clamp(0.0, 1.0);
                c.block(Rect::new(0.0, y as f32, w as f32, 1.0), col.body.alpha((1.0 - near * near * (3.0 - 2.0 * near)) * 0.97));
            }
        }
        if self.has_strip() {
            // What has not come out yet is under the buttons.
            c.within(Rect::new(0.0, (TOOLS - 4.0) * k, w as f32, (top - TOOLS + 4.0) * k), |c| self.paint_tabs(b, c, text, col));
        }
        if !self.prefs.toolbar && !self.search.open {
            let line = b.labels.fit(text, &self.title(), 15.0 * k, Weight::SemiBold, (w as f32 - 200.0 * k).max(10.0));
            let ink = if self.active { col.ink } else { col.ink.alpha(0.5) };
            c.words(&line, (w as f32 - line.width) * 0.5, LIGHTS.1 * k, ink);
            return;
        }
        let capsules = self.capsules().map(|r| r.shift(-left, 0.0));
        let tools: Vec<(Tool, Rect)> = self.tools().into_iter().map(|(t, r)| (t, r.shift(-left, 0.0))).collect();
        for r in capsules.iter().filter(|r| tools.iter().any(|t| r.grow(1.0).contains(t.1.cx(), t.1.cy()))) {
            self.paint_capsule(b, c, r.scale(k), k);
        }
        let [nav, .., search] = capsules;
        c.block(Rect::new(nav.cx() * k, (LIGHTS.1 - 10.0) * k, line_width(k), 20.0 * k), col.line);
        let first = tools.iter().filter(|t| !matches!(t.0, Tool::Back | Tool::Forward)).map(|t| t.1.x).fold(f32::MAX, f32::min);
        let x = nav.right() + 12.5;
        let ink = if self.active { col.ink } else { col.ink.alpha(0.5) };
        let room = first - x - 12.0;
        let title = if self.on_computer() && room < 126.0 { t("Диски", "This PC").into() } else { self.title() };
        b.say(c, text, &title, 15.0, Weight::Bold, x * k, LIGHTS.1 * k, room * k, ink);
        let fold = self.fold.value();
        for (tool, r) in tools {
            let (hot, down) = (self.pointer.over == Some(Spot::Tool(tool)), self.pointer.pressed() == Some(Spot::Tool(tool)));
            let can = match tool {
                Tool::Back => !self.past.is_empty(),
                Tool::Forward => !self.future.is_empty(),
                Tool::Look => !self.focus().chosen.is_empty(),
                _ => true,
            };
            let shown = match tool {
                Tool::NewFolder | Tool::Look | Tool::More => 1.0 - fold * 2.0,
                Tool::Rest => fold * 2.0 - 1.0,
                _ => 1.0,
            };
            let on = tool == Tool::Show(self.prefs.view) || (tool == Tool::Look && self.looking);
            let plate = if on { 0.13 } else if down && can { 0.18 } else if hot && can { 0.07 } else { 0.0 };
            let searching = self.search.open && tool == Tool::Search;
            if plate > 0.0 && !searching && tool != Tool::Clear {
                c.pill(r.grow(-2.5).scale(k), (r.h * 0.5 - 2.5) * k, if self.dark { Rgba::WHITE } else { Rgba::BLACK }.alpha(plate * if on && !self.dark { 0.6 } else { 1.0 }), &mut b.corners);
            }
            let ink = ink.alpha(if can { shown } else { 0.32 * shown });
            let mut put = |s: Sign, dx: f32, size: f32| c.sign(s, (r.cx() + dx) * k, r.cy() * k, k * size, ink);
            match tool {
                Tool::Back => put(Sign::Back, 0.5, 1.0),
                Tool::Forward => put(Sign::Forward, -0.5, 1.0),
                Tool::Refresh => put(Sign::Refresh, 0.0, 1.0),
                Tool::Show(v) => put(sign_of(v), 0.0, 1.0),
                Tool::Views => {
                    put(sign_of(self.prefs.view), -6.5, 1.0);
                    put(Sign::UpDown, 11.0, 0.9);
                }
                Tool::Sort => {
                    put(Sign::Groups, -5.5, 1.0);
                    put(Sign::Down, 12.0, 0.95);
                }
                Tool::NewFolder => put(Sign::NewFolder, 1.0, 1.12),
                Tool::Look => put(Sign::Eye, 0.0, 1.05),
                Tool::More => put(Sign::More, 0.0, 1.0),
                Tool::Rest => put(Sign::Rest, 0.0, 1.0),
                Tool::Search => put(Sign::Search, if self.search.open { 1.0 } else { 0.0 }, if self.search.open { 0.82 } else { 1.0 }),
                Tool::Clear => put(Sign::Clear, 0.0, 1.0),
            }
        }
        if self.search.open {
            let (x, end) = (search.x + 31.0, search.right() - 30.0);
            let cy = LIGHTS.1 * k;
            let room = Rect::new(x, LIGHTS.1 - 12.0, end - x, 24.0).scale(k);
            c.within(room, |c| {
                if self.search.field.is_empty() {
                    let words = format!("{} «{}»", t("Поиск:", "Search:"), self.title());
                    b.say(c, text, &words, 13.0, Weight::Regular, room.x, cy, room.w, col.faint);
                }
                if self.search.focus {
                    self.paint_typed(b, text, c, &self.search.field, (room.x + k, cy, 13.0 * k), col);
                } else {
                    b.say(c, text, &self.search.field.text(), 13.0, Weight::Regular, room.x + k, cy, room.w, col.ink);
                }
            });
            let ends = ends(text, &self.search.field.text(), 13.0 * k, k);
            b.search = Some(TextPlace { at: Rect::new(x + left, search.y, end - x, search.h), ends });
        }
    }

    /// The tabs: a trough with a light plate for the one on view, and a round button for a new one.
    fn paint_tabs(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let (k, left) = (b.k, self.left());
        let on = |a: f32| if self.dark { Rgba::WHITE.alpha(a) } else { Rgba::BLACK.alpha(a) };
        let place = |r: Rect| r.shift(-left, 0.0).scale(k);
        let (trough, plate) = (place(self.trough()), place(self.plate_rect()));
        // On the frames 225 on white, and 245 for the plate.
        c.pill(trough, trough.h * 0.5, on(if self.dark { 0.10 } else { 0.118 }), &mut b.corners);
        let (n, over) = (self.tab_count(), self.pointer.over_tab());
        let quiet = |i: usize| i != self.tabs.at && over != Some(i);
        for i in 0..n {
            let r = place(self.tab_rect(i));
            if i + 1 < n && quiet(i) && quiet(i + 1) {
                c.block(Rect::new(r.right(), r.cy() - 7.0 * k, line_width(k), 14.0 * k), col.line);
            }
            if i != self.tabs.at && over == Some(i) {
                c.pill(r, r.h * 0.5, on(0.055), &mut b.corners);
            }
        }
        if self.dark {
            c.pill(plate, plate.h * 0.5, on(0.15), &mut b.corners);
        } else {
            self.paint_shade(b, c, plate, k);
            c.pill(plate, plate.h * 0.5, Rgba::hex(0xf5f5f5), &mut b.corners);
        }
        c.stroke(plate, plate.h * 0.5, line_width(k), if self.dark { on(0.07) } else { Rgba::WHITE.alpha(0.8) });
        for i in 0..n {
            let (tab, cross) = (self.tab_rect(i), self.tab_cross(i));
            let r = place(tab);
            let taken = over == Some(i) && self.takes() == Some(self.tab_folder(i));
            if taken {
                c.pill(r, r.h * 0.5, col.accent, &mut b.corners);
            }
            let ink = if taken { Rgba::WHITE } else if i == self.tabs.at { col.ink } else { col.soft };
            let ink = if self.active { ink } else { ink.alpha(ink.3 * 0.6) };
            let room = (tab.w - 2.0 * (cross.right() - tab.x + 4.0)).max(tab.w - 40.0).max(0.0);
            let line = b.labels.fit(text, &self.tab_name(i), 12.0 * k, Weight::Medium, room * k);
            c.words(&line, r.cx() - line.width * 0.5, r.cy(), ink);
            if over == Some(i) && self.drag.is_none() && (tab.w > 60.0 || i == self.tabs.at) {
                let spot = place(cross);
                if self.pointer.over == Some(Spot::TabCross(i)) {
                    c.pill(spot, spot.h * 0.5, on(if self.pointer.pressed().is_some() { 0.22 } else { 0.13 }), &mut b.corners);
                }
                c.sign(Sign::Close, spot.cx(), spot.cy(), k * 0.72, col.ink.alpha(0.75));
            }
        }
        let plus = place(self.plus_rect());
        self.paint_capsule(b, c, plus, k);
        let hot = self.pointer.over == Some(Spot::NewTab);
        if hot {
            c.pill(plus.grow(-2.0 * k), plus.h * 0.5 - 2.0 * k, on(if self.pointer.pressed().is_some() { 0.18 } else { 0.07 }), &mut b.corners);
        }
        c.sign(Sign::Plus, plus.cx(), plus.cy(), k, if self.active { col.ink } else { col.ink.alpha(0.5) });
    }

    fn paint_heads(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, w: i32, h: i32, col: &Colours) {
        let (k, left) = (b.k, self.left());
        for (i, (s, r)) in self.head_rects().into_iter().enumerate() {
            let r = r.shift(-left, 0.0).scale(k);
            let on = self.prefs.order.by == s && !self.searching();
            let x = r.x + if i == 0 { 47.0 } else { 7.5 } * k;
            let ink = if on { col.ink } else { col.faint };
            b.say(c, text, s.title(), 11.0, if on { Weight::SemiBold } else { Weight::Regular }, x, r.y + 13.0 * k, r.right() - x - 20.0 * k, ink);
            if on {
                let sign = if self.prefs.order.back { Sign::Falling } else { Sign::Rising };
                c.sign(sign, r.right() - 11.0 * k, r.y + 13.5 * k, k * 0.9, col.faint);
            }
            if i > 0 {
                c.block(Rect::new(r.x, r.y + 4.0 * k, line_width(k), 18.0 * k), col.line);
            }
        }
        c.block(Rect::new(0.0, h as f32 - line_width(k), w as f32, line_width(k)), col.line);
    }

    fn paint_capsule(&self, b: &mut Cache, c: &mut Scene, r: Rect, k: f32) {
        let round = r.h * 0.5;
        if self.dark {
            c.pill(r, round, Rgba::hex(0x121213).alpha(0.82), &mut b.corners);
            c.stroke(r, round, line_width(k), Rgba::WHITE.alpha(0.085));
            return;
        }
        self.paint_shade(b, c, r, k);
        c.pill(r, round, Rgba::WHITE, &mut b.corners);
    }

    /// The soft shadow under something round that lies on a light ground.
    fn paint_shade(&self, b: &mut Cache, c: &mut Scene, r: Rect, k: f32) {
        let (w, h, room) = (r.w.round() as i32, r.h.round() as i32, (14.0 * k) as i32);
        if b.shades.len() > 60 {
            b.shades.clear();
        }
        let shade = b.shades.entry((w, h)).or_insert_with(|| {
            let mut s = Canvas::new(w + 2 * room, h + 2 * room);
            s.shadow(Rect::new(room as f32, room as f32, w as f32, h as f32), h as f32 * 0.5, 7.0 * k, 2.5 * k, 0.095);
            Arc::new(s)
        });
        c.stamp(shade, r.x.round() as i32 - room, r.y.round() as i32 - room, 1.0);
    }

    /// The three buttons of the window. Without the keyboard they are grey until the pointer is on them.
    fn paint_lights(&self, b: &mut Cache, c: &mut Scene, dx: f32) {
        let k = b.k;
        let hot = matches!(self.pointer.over, Some(Spot::Light(_)));
        for i in 0..3 {
            let r = self.light_rect(i).scale(k).shift(dx, 0.0);
            let down = self.pointer.pressed() == Some(Spot::Light(i));
            // In full screen it cannot be minimized (scene 98).
            let dead = i == 1 && self.full;
            let grey = Rgba::hex(if self.dark { 0x4a4a4c } else { 0xd3d3d6 });
            c.pill(r, r.h * 0.5, if (self.active || hot) && !dead { lights::colour(i, down) } else { grey }, &mut b.corners);
            if hot && !dead {
                c.sign(lights::sign(i, self.full), r.cx(), r.cy(), k * 0.92, Rgba::BLACK.alpha(0.55));
            }
        }
    }

    /// What the pointer carries: the icons on top of each other and how many they are.
    pub fn ghost(&self, text: &mut Text, k: f32) -> Option<Canvas> {
        let d = self.drag.as_ref().filter(|d| d.own)?;
        let of = |p: &Path| self.list(p.parent()?)?.iter().find(|e| same(&e.path, p)).map(|e| e.icon.clone());
        let mut c = Canvas::new((92.0 * k) as i32, (84.0 * k) as i32);
        let wide = c.w as f32;
        on(&mut c, |c| {
            for (i, path) in d.files.iter().take(3).enumerate().rev() {
                if let Some(b) = of(path).and_then(|i| self.icons.get(&i)) {
                    let s = Arc::new(scaled(b, (ICON * k) as i32, (ICON * k) as i32));
                    c.stamp(&s, ((6.0 + 6.0 * i as f32) * k) as i32, ((4.0 + 4.0 * i as f32) * k) as i32, 0.78);
                }
            }
            if d.files.len() > 1 {
                let line = Labels::default().fit(text, &d.files.len().to_string(), 11.0 * k, Weight::SemiBold, wide);
                let w = (line.width + 12.0 * k).max(20.0 * k);
                let r = Rect::new(wide - w - 2.0 * k, 0.0, w, 20.0 * k);
                c.pill(r, 10.0 * k, Rgba::hex(0xff3b30), &mut Corners::default());
                c.words(&line, r.cx() - line.width * 0.5, r.cy(), Rgba::WHITE);
            }
        });
        Some(c)
    }
}

fn sign_of(v: View) -> Sign {
    match v {
        View::Icons => Sign::Grid,
        View::List => Sign::List,
        View::Columns => Sign::Columns,
        View::Gallery => Sign::Gallery,
    }
}

/// Where every letter of a text ends, in points.
fn ends(text: &mut Text, s: &str, size: f32, k: f32) -> Vec<f32> {
    s.char_indices().map(|(i, c)| text.line(&s[..i + c.len_utf8()], size, Weight::Regular).width / k).collect()
}

/// The beginning of a text file on a small sheet.
fn paint_page(b: &mut Cache, c: &mut Scene, text: &mut Text, r: Rect, lines: &[String], dark: bool) {
    let k = b.k;
    let r = r.scale(k);
    let (paper, ink) = if dark { (Rgba::hex(0x252527), Rgba::WHITE.alpha(0.78)) } else { (Rgba::hex(0xfbfbfc), Rgba::BLACK.alpha(0.75)) };
    c.pill(r, 6.0 * k, paper, &mut b.corners);
    c.stroke(r, 6.0 * k, line_width(k), if dark { Rgba::WHITE.alpha(0.12) } else { Rgba::BLACK.alpha(0.12) });
    let (size, step) = (8.5 * k, 11.5 * k);
    c.within(r.grow(-6.0 * k), |c| {
        for (i, s) in lines.iter().take(((r.h - 16.0 * k) / step) as usize).enumerate() {
            // Only as much of a line as can be seen has to be set.
            let part: String = s.chars().take(110).collect::<String>().replace('\t', "    ");
            let line = b.labels.fit(text, &part, size, Weight::Regular, f32::MAX);
            c.words(&line, r.x + 10.0 * k, r.y + 14.0 * k + i as f32 * step, ink);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::glass::Backdrop;

    #[test]
    fn sidebar_reuses_pixels_and_matches_a_fresh_render_on_moves_and_resizes() {
        let f = Finder::new(Path::new("C:\\"), Prefs::default());
        let background: Vec<_> = (0..400 * 700).map(|i| [(i / 260) as u8, (i % 400 / 2) as u8, 131, 255]).collect();
        let pane = Pane::new(glass(false), &Backdrop::new(400, 700, &background, 7.0));
        let mut cache = Cache { k: 1.0, ..Default::default() };
        let mut address = None;
        for (height, x, anew) in [(592, 0.0, true), (563, 0.0, false), (528, 0.0, false),
            (528, 80.0, true), (571, 80.0, false), (571, 80.0, false)]
        {
            let side = Rect::new(INSET, INSET, 145.0, height as f32 - INSET * 2.0);
            let draw = |b: &mut Cache| f.paint_glass(b, &pane, (x, 0.0), (156, height), side, anew);
            let now = draw(&mut cache);
            let exact = draw(&mut Cache { k: 1.0, ..Default::default() });
            assert!(now.px == exact.px);
            if let Some(old) = address { assert_eq!(old, now.px.as_ptr()); }
            address = Some(now.px.as_ptr());
            cache.glass = Some(now);
        }
    }
}
