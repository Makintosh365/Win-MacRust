//! Stage Manager: the group of windows in use stands in the middle, all others are small tilted stacks at the left edge.
//!
//! Sizes and times come from frames of macOS 26 (chapters `stage1` to `stage5` of the description, and the recording they
//! link to: a display of 1440 x 810 points, one point is 1.333 pixels of it). The tests hold both against each other.
//!
//! A sheet, the small picture of a window, is a rectangle that is turned about its left edge, away from the eye. The eye
//! looks at the middle of the display: that is why the upper stacks fall to the right and the lower ones rise.

use std::collections::HashMap;

use super::motion::{Ramp, Spring};
use crate::gfx::canvas::Rect;

/// How far a sheet is turned, in radians, and how quickly it gets smaller in the distance, for every point of its width.
const TURN: f32 = 0.78;
const BEND: f32 = 0.00062;
/// Left edge of the last sheet of a stack, how far the next one stands out from behind it, and the room between two stacks.
const LEFT: f32 = 16.0;
const STEP: f32 = 16.0;
const GAP: f32 = 30.7;
/// Sheets are this part of their windows, but not lower than `LEAST`, not higher than `MOST` and not wider than `WIDEST`.
const PART: f32 = 0.166;
const LEAST: f32 = 95.2;
const MOST: f32 = 134.0;
const WIDEST: f32 = 238.0;
/// So many windows of a stack can be seen; the others are behind the last one.
const SEEN: usize = 3;
/// A group of several programs: how high its first sheet is, how wide each of them may be, and how far the last one stands to
/// the right and up. All of them are the same part of their windows.
const MIXED: f32 = 87.5;
const MIXED_WIDEST: f32 = 165.0;
const MIXED_STEP: f32 = 68.0;
const MIXED_RISE: f32 = 15.0;
/// The icons: their side, how far they stick out to the left of the last sheet and below the first one, and their distance.
pub const ICON: f32 = 32.0;
const ICON_OUT: f32 = 6.0;
const ICON_DOWN: f32 = 6.5;
const ICON_STEP: f32 = 34.5;
/// How much larger a stack gets under the pointer, and how long that takes.
const LIFT: f32 = 0.073;
const GLOW: f32 = 0.26;
/// The room the strip needs: a window that reaches further to the left sends it away.
pub const ROOM: f32 = 168.0;
/// As far as this the pointer is on the strip: it stays there over a window, and what is carried here gets small.
pub const REACH: f32 = 214.0;
/// How wide everything is that the strip can ever show, with shadows, and how far away it is when it is gone.
pub const WIDTH: f32 = 300.0;
const AWAY: f32 = 300.0;
/// Free room above the first stack and below the last one, at least.
const MARGIN: f32 = 14.0;
/// The corners of a sheet in the strip.
pub const CORNER: f32 = 4.0;

/// Where a sheet is, in points: the middle between its left and its right edge as they are seen, the height of the middle of
/// its left edge, how high that edge is, how wide the sheet would be unturned, and how far it is turned (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub cx: f32,
    pub mid: f32,
    pub high: f32,
    pub wide: f32,
    pub tilt: f32,
}

/// The outline of a sheet as it is seen: its left and right edge, and where each of them begins and ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub left: f32,
    pub right: f32,
    pub near: (f32, f32),
    pub far: (f32, f32),
}

impl Pose {
    pub fn flat(r: Rect) -> Pose {
        Pose { cx: r.cx(), mid: r.cy(), high: r.h, wide: r.w, tilt: 0.0 }
    }

    fn standing(left: f32, mid: f32, (wide, high): (f32, f32), tilt: f32) -> Pose {
        let p = Pose { cx: 0.0, mid, high, wide, tilt };
        Pose { cx: left + p.seen() * 0.5, ..p }
    }

    /// How large its right edge is next to the left one.
    pub fn far(&self) -> f32 {
        1.0 / (1.0 + BEND * self.wide * (self.tilt * TURN).sin() / TURN.sin())
    }

    /// How wide it is as it is seen.
    pub fn seen(&self) -> f32 {
        self.wide * (self.tilt * TURN).cos() * self.far()
    }

    /// The same sheet under the pointer, 0 to 1.
    pub fn lifted(&self, lit: f32) -> Pose {
        let s = 1.0 + LIFT * lit;
        Pose { high: self.high * s, wide: self.wide * s, ..*self }
    }

    pub fn shift(&self, dx: f32) -> Pose {
        Pose { cx: self.cx + dx, ..*self }
    }

    /// `horizon` is the height of the eye: the middle of the display.
    pub fn quad(&self, horizon: f32) -> Quad {
        let (w, far) = (self.seen() * 0.5, self.far());
        let near = (self.mid - self.high * 0.5, self.mid + self.high * 0.5);
        let back = |y: f32| horizon + (y - horizon) * far;
        Quad { left: self.cx - w, right: self.cx + w, near, far: (back(near.0), back(near.1)) }
    }
}

impl Quad {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let part = (x - self.left) / (self.right - self.left).max(0.01);
        let at = |a: f32, b: f32| a + (b - a) * part;
        (0.0..1.0).contains(&part) && y >= at(self.near.0, self.far.0) && y < at(self.near.1, self.far.1)
    }

    pub fn bounds(&self) -> Rect {
        let (top, bottom) = (self.near.0.min(self.far.0), self.near.1.max(self.far.1));
        Rect::new(self.left, top, self.right - self.left, bottom - top)
    }

    /// The largest distance between edges of two of them.
    fn apart(&self, o: &Quad) -> f32 {
        let d = [self.left - o.left, self.right - o.right, self.near.0 - o.near.0, self.near.1 - o.near.1, self.far.0 - o.far.0, self.far.1 - o.far.1];
        d.iter().fold(0.0, |a: f32, b| a.max(b.abs()))
    }
}

/// How quickly the parts of a pose follow, in radians a second. Each fits what was measured of the edges of windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    cx: f32,
    mid: f32,
    size: f32,
    tilt: f32,
}

/// Out of the strip onto its place, into the strip, and within the strip.
pub const OUT: Way = Way { cx: 18.4, mid: 17.3, size: 18.5, tilt: 19.0 };
pub const IN: Way = Way { cx: 15.2, mid: 17.5, size: 16.5, tilt: 18.0 };
pub const ALONG: Way = Way { cx: 22.0, mid: 17.5, size: 17.5, tilt: 17.5 };

/// A pose on its way to another one. A new goal on the way is no jump.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    cx: Spring,
    mid: Spring,
    high: Spring,
    wide: Spring,
    tilt: Spring,
}

impl Motion {
    pub fn at(p: Pose) -> Motion {
        Motion { cx: Spring::at(p.cx), mid: Spring::at(p.mid), high: Spring::at(p.high), wide: Spring::at(p.wide), tilt: Spring::at(p.tilt) }
    }

    pub fn pose(&self) -> Pose {
        Pose { cx: self.cx.value, mid: self.mid.value, high: self.high.value, wide: self.wide.value, tilt: self.tilt.value }
    }

    /// Returns whether it is still moving.
    pub fn step(&mut self, to: &Pose, way: &Way, dt: f32) -> bool {
        let go = |s: &mut Spring, to: f32, speed: f32| s.step(to, std::f32::consts::TAU / speed, dt);
        go(&mut self.cx, to.cx, way.cx);
        go(&mut self.mid, to.mid, way.mid);
        go(&mut self.high, to.high, way.size);
        go(&mut self.wide, to.wide, way.size);
        go(&mut self.tilt, to.tilt, way.tilt);
        let now = self.pose();
        let near = [(now.cx, to.cx), (now.mid, to.mid), (now.high, to.high), (now.wide, to.wide)].iter().all(|(a, b)| (a - b).abs() < 0.12);
        if near && (now.tilt - to.tilt).abs() < 0.002 {
            *self = Motion::at(*to);
        }
        self.pose() != *to
    }

    /// How far the edges of a sheet still are from where they belong.
    pub fn left_to_go(&self, to: &Pose, horizon: f32) -> f32 {
        self.pose().quad(horizon).apart(&to.quad(horizon))
    }
}

/// How bright a sheet is at its left and at its right edge, and how solid it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub bright: (f32, f32),
    pub solid: (f32, f32),
}

/// `rank` counts from the first sheet of a stack to the back. `tilt` is how much of the way into the strip it has gone,
/// `lit` how much of the light of the pointer there is on it.
pub fn shade(rank: f32, tilt: f32, lit: f32) -> Shade {
    let away = tilt.clamp(0.0, 1.0) * (1.0 - lit);
    // Over a window the sheets are not turned and let nothing shine through, but those behind are darker all the same.
    let behind = 0.135 * rank * (1.0 - lit);
    let bright = |b: f32| 1.0 - (1.0 - b) * away - behind;
    let solid = |s: f32| 1.0 - (1.0 - s + 0.03 * rank) * away;
    Shade { bright: (bright(0.965), bright(0.855)), solid: (solid(0.91), solid(0.85)) }
}

/// The light of the pointer on a stack.
#[derive(Clone, Copy, Debug)]
pub struct Light(Ramp);

impl Default for Light {
    fn default() -> Self {
        Light(Ramp::at(0.0))
    }
}

impl Light {
    pub fn step(&mut self, on: bool, dt: f32) -> bool {
        self.0.step(on, GLOW, dt)
    }

    pub fn value(&self) -> f32 {
        self.0.value()
    }
}

// ---- who is where

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: u32,
    /// The first one is the one that was in front last.
    pub windows: Vec<isize>,
    /// Grows with every use.
    pub used: u32,
}

/// The windows of one display and their groups. At first there is one for every program.
#[derive(Default)]
pub struct Groups {
    stage: Option<Group>,
    /// From the highest place to the lowest.
    strip: Vec<Group>,
    programs: HashMap<isize, String>,
    clock: u32,
}

impl Groups {
    /// The windows that are there now, the one in front first. Its program gets the stage.
    pub fn begin(windows: &[(isize, String)]) -> Groups {
        let mut g = Groups::default();
        let mut names: Vec<&str> = Vec::new();
        for (id, program) in windows {
            g.programs.insert(*id, program.clone());
            match names.iter().position(|n| n == program) {
                Some(i) => g.strip[i].windows.push(*id),
                None => {
                    names.push(program);
                    let new = g.group(vec![*id]);
                    g.strip.push(new);
                }
            }
        }
        // The last one was in use the longest time ago.
        let n = g.strip.len() as u32;
        g.strip.iter_mut().enumerate().for_each(|(i, s)| s.used = n - i as u32);
        if !g.strip.is_empty() {
            g.stage = Some(g.strip.remove(0));
        }
        g
    }

    fn group(&mut self, windows: Vec<isize>) -> Group {
        self.clock += 1;
        Group { id: self.clock, windows, used: self.clock }
    }

    pub fn stage(&self) -> &[isize] {
        self.stage.as_ref().map_or(&[], |g| &g.windows)
    }

    pub fn strip(&self) -> &[Group] {
        &self.strip
    }

    pub fn program(&self, id: isize) -> Option<&str> {
        self.programs.get(&id).map(String::as_str)
    }

    pub fn is_on_stage(&self, id: isize) -> bool {
        self.stage().contains(&id)
    }

    fn place_of(&self, id: isize) -> Option<usize> {
        self.strip.iter().position(|g| g.windows.contains(&id))
    }

    /// The group takes the stage, and what stood there takes its place.
    pub fn choose(&mut self, group: u32) -> bool {
        let Some(i) = self.strip.iter().position(|g| g.id == group) else { return false };
        self.clock += 1;
        let mut new = self.strip.remove(i);
        new.used = self.clock;
        if let Some(mut old) = self.stage.replace(new) {
            // It was in use until now: next to the one in front nothing is newer.
            old.used = old.used.max(self.clock - 1);
            self.strip.insert(i, old);
        }
        true
    }

    /// Somebody has brought a window to the front: its group comes with it. Returns whether anything has changed.
    pub fn show(&mut self, id: isize) -> bool {
        let chosen = self.place_of(id).map(|i| self.strip[i].id).is_some_and(|g| self.choose(g));
        self.first(id) || chosen
    }

    fn first(&mut self, id: isize) -> bool {
        let Some(g) = &mut self.stage else { return false };
        match g.windows.iter().position(|w| *w == id) {
            Some(i) if i > 0 => {
                let w = g.windows.remove(i);
                g.windows.insert(0, w);
                true
            }
            _ => false,
        }
    }

    /// A new window. One that opens without coming to the front stays where it is: nobody has asked for anything to go.
    fn enter(&mut self, id: isize, program: String, is_front: bool) {
        let is_known = |s: &Self, g: &Group| g.windows.iter().any(|w| s.program(*w) == Some(&program));
        let here = self.stage.as_ref().is_some_and(|g| is_known(self, g));
        let home = self.strip.iter().position(|g| is_known(self, g));
        self.programs.insert(id, program);
        match &mut self.stage {
            Some(g) if here && is_front => g.windows.insert(0, id),
            Some(g) if here || !is_front => g.windows.push(id),
            _ => match home {
                Some(i) => {
                    self.strip[i].windows.insert(0, id);
                    self.show(id);
                }
                None => {
                    let new = self.group(vec![id]);
                    if let Some(old) = self.stage.replace(new) {
                        self.strip.push(old);
                    }
                }
            },
        }
    }

    /// A window that had opened behind others has come to the front after all: it is treated as if it had been there from the
    /// start. Returns whether anything has changed but the order.
    pub fn part(&mut self, id: isize) -> bool {
        let Some(program) = self.program(id).map(str::to_string).filter(|_| self.is_on_stage(id)) else { return self.show(id) };
        if self.stage().iter().all(|w| *w == id) || self.stage().iter().any(|w| *w != id && self.program(*w) == Some(&program)) {
            self.first(id);
            return false;
        }
        self.forget(id);
        self.enter(id, program, true);
        true
    }

    /// Takes over which windows there are; `front` is the one in front, if it is one of them. Returns whether anything has
    /// changed.
    pub fn look(&mut self, there: &[(isize, String)], front: isize) -> bool {
        let gone: Vec<isize> = self.programs.keys().copied().filter(|id| !there.iter().any(|t| t.0 == *id)).collect();
        gone.iter().for_each(|id| self.forget(*id));
        let mut changed = !gone.is_empty();
        for (id, program) in there.iter().filter(|t| !self.programs.contains_key(&t.0)).cloned().collect::<Vec<_>>() {
            changed = true;
            self.enter(id, program, id == front);
        }
        changed
    }

    /// A window is not there any more, or is none of ours.
    pub fn forget(&mut self, id: isize) {
        self.programs.remove(&id);
        self.strip.iter_mut().chain(&mut self.stage).for_each(|g| g.windows.retain(|w| *w != id));
        self.strip.retain(|g| !g.windows.is_empty());
        self.stage.take_if(|g| g.windows.is_empty());
    }

    /// The desktop was clicked: everything goes, to the lowest place.
    pub fn clear(&mut self) -> bool {
        let old = self.stage.take();
        let some = old.is_some();
        self.strip.extend(old);
        some
    }

    /// A window out of a stack joins those on the stage.
    pub fn add(&mut self, id: isize) -> bool {
        let Some(i) = self.place_of(id) else { return false };
        self.strip[i].windows.retain(|w| *w != id);
        if self.strip[i].windows.is_empty() {
            self.strip.remove(i);
        }
        match &mut self.stage {
            Some(g) => g.windows.insert(0, id),
            None => self.stage = Some(self.group(vec![id])),
        }
        true
    }

    /// A window leaves the stage: to others of its program, or as a group of its own below all others.
    pub fn take_out(&mut self, id: isize) -> bool {
        if !self.is_on_stage(id) {
            return false;
        }
        if let Some(g) = &mut self.stage {
            g.windows.retain(|w| *w != id);
        }
        self.stage.take_if(|g| g.windows.is_empty());
        let own = self.program(id).map(str::to_string);
        let home = self.strip.iter().position(|g| g.windows.iter().all(|w| self.program(*w) == own.as_deref()));
        match home {
            Some(i) => {
                self.clock += 1;
                self.strip[i].windows.insert(0, id);
                self.strip[i].used = self.clock;
            }
            None => {
                let new = self.group(vec![id]);
                self.strip.push(new);
            }
        }
        true
    }
}

// ---- how the strip is laid out

/// A window of a group, with its size in points.
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub id: isize,
    pub program: &'a str,
    pub size: (f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub id: isize,
    pub pose: Pose,
    /// How far behind it is, for its shade.
    pub rank: f32,
    /// Another one hides it.
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub group: u32,
    /// The first one in front.
    pub sheets: Vec<Sheet>,
    /// The programs whose icons it has, from the left.
    pub programs: Vec<String>,
}

/// How large the sheet of a window is.
fn small((w, h): (f32, f32)) -> (f32, f32) {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let s = PART.max(LEAST / h).min(MOST / h).min(WIDEST / w).min(0.6);
    (w * s, h * s)
}

/// The names of the programs of a group. The one in front comes last, as on the frames.
fn programs(members: &[Member]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for m in members {
        if !all.iter().any(|p| p == m.program) {
            all.push(m.program.to_string());
        }
    }
    all.truncate(3);
    all.reverse();
    all
}

/// The sheets of a group around the height 0, and how high all of it is.
fn stack(members: &[Member], tilt: f32) -> (Vec<Sheet>, f32) {
    let several = members.iter().any(|m| m.program != members[0].program);
    let last = members.len().min(SEEN) - 1;
    let sheet = |i: usize, pose: Pose, rank: f32| Sheet { id: members[i].id, pose, rank, hidden: i > last };
    if !several {
        // They stand one behind the other, the first one furthest to the right.
        let sizes: Vec<(f32, f32)> = members.iter().map(|m| small(m.size)).collect();
        let high = sizes.iter().take(SEEN).fold(0.0, |a: f32, s| a.max(s.1));
        let sheets = sizes.iter().enumerate().map(|(i, size)| {
            let rank = i.min(last);
            sheet(i, Pose::standing(LEFT + STEP * (last - rank) as f32, 0.0, *size, tilt), rank as f32)
        });
        return (sheets.collect(), high);
    }
    let all = MIXED + MIXED_RISE;
    let common = MIXED / members[0].size.1.max(1.0);
    let sheets = members.iter().enumerate().map(|(i, m)| {
        let part = i.min(last) as f32 / last as f32;
        let (w, h) = (m.size.0.max(1.0), m.size.1.max(1.0));
        let s = common.min(MIXED / h).min(MIXED_WIDEST / w);
        // From the lower left to the upper right, the first one in front of all.
        let top = -all * 0.5 + MIXED_RISE * (1.0 - part);
        sheet(i, Pose::standing(LEFT + MIXED_STEP * part, top + h * s * 0.5, (w * s, h * s), tilt), 0.4 * part)
    });
    (sheets.collect(), all)
}

/// Lays out the strip in `area`, the free part of the display: from the groups that have room there, those that were in use
/// last, in the order of their places. Over a window they are not turned: then `flat`.
pub fn lay_out(groups: &[(&Group, Vec<Member>)], area: Rect, flat: bool) -> Vec<Stack> {
    let tilt = if flat { 0.0 } else { 1.0 };
    let mut all: Vec<(&Group, Vec<Sheet>, f32, Vec<String>)> = groups
        .iter()
        .filter(|g| !g.1.is_empty())
        .map(|(g, members)| {
            let (sheets, high) = stack(members, tilt);
            (*g, sheets, high, programs(members))
        })
        .collect();
    let height = |all: &[(&Group, Vec<Sheet>, f32, Vec<String>)]| all.iter().map(|s| s.2 + GAP).sum::<f32>() - GAP;
    while all.len() > 1 && height(&all) > area.h - 2.0 * MARGIN {
        let oldest = (0..all.len()).min_by_key(|i| all[*i].0.used).unwrap_or(0);
        all.remove(oldest);
    }
    let mut y = area.cy() - height(&all) * 0.5;
    all.into_iter()
        .map(|(g, mut sheets, high, programs)| {
            sheets.iter_mut().for_each(|s| s.pose.mid += y + high * 0.5);
            y += high + GAP;
            Stack { group: g.id, sheets, programs }
        })
        .collect()
}

/// How far everything is moved while the strip is gone.
pub fn away(p: Pose) -> Pose {
    p.shift(-AWAY)
}

/// Where the icons of a stack are whose sheets are there now, from the left. They go with them, but do not grow.
pub fn icons(sheets: impl Iterator<Item = Quad>, n: usize) -> Vec<Rect> {
    let (left, bottom) = sheets.fold((f32::MAX, f32::MIN), |(l, b), q| (l.min(q.left), b.max(q.near.1)));
    if left == f32::MAX {
        return Vec::new();
    }
    (0..n).map(|i| Rect::new(left - ICON_OUT + ICON_STEP * i as f32, bottom + ICON_DOWN - ICON, ICON, ICON)).collect()
}

impl Stack {
    /// Whether a point is on it, and on which sheet. The gaps between its sheets belong to it too.
    pub fn hit(&self, x: f32, y: f32, horizon: f32) -> Option<isize> {
        let seen = || self.sheets.iter().filter(|s| !s.hidden);
        let on_sheet = seen().find(|s| s.pose.quad(horizon).contains(x, y)).map(|s| s.id);
        on_sheet.or_else(|| {
            let icons = icons(seen().map(|s| s.pose.quad(horizon)), self.programs.len());
            icons.iter().any(|r| r.contains(x, y)).then_some(self.sheets.first()?.id)
        })
    }
}

/// Whether windows leave the strip the room it needs.
pub fn has_room(windows: impl Iterator<Item = Rect>, stacks: &[Stack], horizon: f32) -> bool {
    let taken: Vec<Rect> = stacks.iter().flat_map(|s| s.sheets.iter().map(|s| s.pose.quad(horizon).bounds())).collect();
    let (top, bottom) = taken.iter().fold((f32::MAX, f32::MIN), |(t, b), r| (t.min(r.y), b.max(r.bottom())));
    !windows.into_iter().any(|w| w.x < ROOM && w.right() > 0.0 && w.y < bottom + ICON_DOWN && w.bottom() > top)
}

// ---- a sheet in the hand

/// A sheet that is dragged: in the strip it is small, elsewhere as large as its window. The point at which it was taken
/// stays under the pointer.
pub struct Carried {
    /// That point, as a part of its width and height.
    grab: (f32, f32),
    size: Spring,
    tilt: Spring,
    /// How far it still is from the pointer.
    lag: (Spring, Spring),
    full: (f32, f32),
    little: (f32, f32),
}

/// How quickly it follows, in radians a second.
const FOLLOW: f32 = 26.0;

impl Carried {
    /// Takes a sheet at `at` as it is now. `full` is the size of its window.
    pub fn new(pose: Pose, at: (f32, f32), full: (f32, f32), horizon: f32) -> Carried {
        let q = pose.quad(horizon);
        let grab = (((at.0 - q.left) / (q.right - q.left).max(1.0)).clamp(0.02, 0.98), ((at.1 - q.near.0) / pose.high.max(1.0)).clamp(0.02, 0.98));
        let little = small(full);
        let size = ((pose.high - little.1) / (full.1 - little.1).max(1.0)).clamp(0.0, 1.0);
        let mut c = Carried { grab, size: Spring::at(size), tilt: Spring::at(pose.tilt), lag: (Spring::at(0.0), Spring::at(0.0)), full, little };
        let p = c.pose(at);
        c.lag = (Spring::at(pose.cx - p.cx), Spring::at(pose.mid - p.mid));
        c
    }

    /// Whether it would go back into the strip if it were let go here.
    pub fn is_home(at: (f32, f32)) -> bool {
        at.0 < REACH
    }

    pub fn step(&mut self, at: (f32, f32), dt: f32) {
        let time = std::f32::consts::TAU / FOLLOW;
        self.size.step(if Self::is_home(at) { 0.0 } else { 1.0 }, time, dt);
        self.tilt.step(0.0, time, dt);
        self.lag.0.step(0.0, time, dt);
        self.lag.1.step(0.0, time, dt);
    }

    pub fn pose(&self, at: (f32, f32)) -> Pose {
        let mix = |a: f32, b: f32| a + (b - a) * self.size.value;
        let (wide, high) = (mix(self.little.0, self.full.0), mix(self.little.1, self.full.1));
        let p = Pose { cx: 0.0, mid: 0.0, high, wide, tilt: self.tilt.value };
        let cx = at.0 + (0.5 - self.grab.0) * p.seen() + self.lag.0.value;
        Pose { cx, mid: at.1 + (0.5 - self.grab.1) * high + self.lag.1.value, ..p }
    }

    /// Where its window goes when it is let go: with its title in sight.
    pub fn place(&self, at: (f32, f32), area: Rect) -> Rect {
        let (w, h) = self.full;
        let (x, y) = (at.0 - self.grab.0 * w, at.1 - self.grab.1 * h);
        let edge = 120.0f32.min(w);
        Rect::new(x.clamp(area.x + edge - w, area.right() - edge), y.clamp(area.y, (area.bottom() - 60.0).max(area.y)), w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pixels of the recording to a point, its display, and the part of that below the menu bar.
    const PX: f32 = 4.0 / 3.0;
    const HORIZON: f32 = 405.0;
    const AREA: Rect = Rect::new(0.0, 31.5, 1440.0, 778.5);

    fn member(id: isize, program: &str, w: f32, h: f32) -> Member<'_> {
        Member { id, program, size: (w / PX, h / PX) }
    }

    fn group(id: u32) -> Group {
        Group { id, windows: Vec::new(), used: id }
    }

    /// The four stacks of the recording, with their windows as large as they are there when they are in front.
    fn recorded(flat: bool) -> Vec<Stack> {
        let g = [group(1), group(2), group(3), group(4)];
        let finder = (0..3).map(|i| member(i, "finder", 1226.0, 652.0)).collect();
        let mail = vec![member(20, "mail", 1010.0, 651.0), member(21, "mail", 1700.0, 804.0)];
        lay_out(&[(&g[0], finder), (&g[1], vec![member(10, "notes", 1107.0, 657.0)]), (&g[2], mail), (&g[3], vec![member(30, "safari", 1920.0, 1016.0)])], AREA, flat)
    }

    fn near(a: f32, px: f32, by: f32, what: &str) {
        assert!((a * PX - px).abs() < by, "{what}: {} and not {px}", a * PX);
    }

    #[test]
    fn the_stacks_are_those_of_the_mac() {
        let all = recorded(false);
        // Left, right, and top and bottom of either edge, in pixels, at 1:00.6.
        let seen = [
            (0, 0, [63.9, 213.8, 221.5, 348.4, 254.0, 368.2]),
            (1, 0, [20.9, 161.4, 389.4, 516.5, 403.1, 519.2]),
            (2, 0, [42.9, 171.2, 561.3, 689.0, 558.5, 675.7]),
            (2, 1, [20.9, 198.3, 556.8, 690.3, 554.9, 673.2]),
            (3, 0, [21.5, 216.8, 731.7, 900.4, 706.5, 853.0]),
        ];
        for (stack, sheet, px) in seen {
            let q = all[stack].sheets[sheet].pose.quad(HORIZON);
            for (i, a) in [q.left, q.right, q.near.0, q.near.1, q.far.0, q.far.1].into_iter().enumerate() {
                near(a, px[i], 5.0, &format!("stack {stack}, sheet {sheet}, edge {i}"));
            }
        }
        // The icons of the four: left edge and lower edge.
        for (i, bottom) in [356.8, 524.6, 699.0, 909.4].into_iter().enumerate() {
            let s = &all[i];
            let r = icons(s.sheets.iter().map(|s| s.pose.quad(HORIZON)), s.programs.len());
            near(r[0].x, 13.5, 1.5, "icon");
            near(r[0].bottom(), bottom, 3.0, "icon");
        }
    }

    #[test]
    fn over_a_window_the_stacks_are_not_turned() {
        // At 1:43.8: the three sheets of the Finder.
        let all = recorded(true);
        for (i, left) in [64.1, 42.6, 21.5].into_iter().enumerate() {
            let q = all[0].sheets[i].pose.quad(HORIZON);
            near(q.left, left, 1.5, "left");
            assert_eq!((q.near, q.far.0), (q.far, q.near.0), "upright");
        }
        near(all[0].sheets[0].pose.quad(HORIZON).right, 303.7, 3.0, "right");
        assert!(all.iter().flat_map(|s| &s.sheets).all(|s| s.pose.quad(HORIZON).right < WIDTH - 10.0));
    }

    #[test]
    fn a_stack_lifts_under_the_pointer() {
        // The Finder at 1:06.4.
        let q = recorded(false)[0].sheets[0].pose.lifted(1.0).quad(HORIZON);
        for (a, px) in [(q.left, 57.1), (q.right, 218.0), (q.near.0, 217.0), (q.near.1, 353.5), (q.far.0, 251.8), (q.far.1, 373.0)] {
            near(a, px, 5.0, "lifted");
        }
        // White next to the left edge, near the right one, and on the second sheet, with nothing behind.
        let s = shade(0.0, 1.0, 0.0);
        assert!((s.bright.0 - 0.96).abs() < 0.02 && (s.bright.1 - 0.855).abs() < 0.02 && (s.solid.1 - 0.85).abs() < 0.02);
        assert!((shade(1.0, 1.0, 0.0).bright.1 - 0.71).abs() < 0.03 && (shade(2.0, 1.0, 0.0).bright.0 - 0.69).abs() < 0.03);
        assert_eq!(shade(1.0, 1.0, 1.0), Shade { bright: (1.0, 1.0), solid: (1.0, 1.0) });
        assert_eq!(shade(0.0, 0.0, 0.0).solid, (1.0, 1.0));
    }

    #[test]
    fn a_group_of_two_programs_shows_both_and_their_icons() {
        // Pages in front of Notes at 3:00.4, in the third of four places there.
        let g = group(1);
        let all = lay_out(&[(&g, vec![member(1, "pages", 1382.0, 748.0), member(2, "notes", 1107.0, 657.0)])], AREA, false);
        let (a, b) = (all[0].sheets[0].pose.quad(660.0 / PX), all[0].sheets[1].pose.quad(660.0 / PX));
        near(a.left, 23.0, 3.0, "Pages");
        near(a.right, 168.0, 8.0, "Pages");
        near(a.near.1 - a.near.0, 116.7, 2.0, "its height");
        near(b.left - a.left, 90.6, 3.0, "Notes");
        near(b.right, 225.4, 12.0, "Notes");
        near(a.near.0 - b.near.0, 20.0, 2.0, "Notes is higher");
        near(b.near.1 - b.near.0, 105.0, 4.0, "and not as large");
        assert_eq!(all[0].programs, ["notes", "pages"]);
        let i = icons(all[0].sheets.iter().map(|s| s.pose.quad(HORIZON)), 2);
        near(i[1].x - i[0].x, 46.0, 1.0, "the second icon");
    }

    #[test]
    fn windows_fly_as_on_the_mac() {
        // The edges of the window in front at so many seconds after the click at 1:17.54.
        let step = |m: &mut Motion, to: &Pose, way: &Way, now: &mut f32, at: f32| {
            while *now < at - 1e-5 {
                let dt = (at - *now).min(0.0069);
                m.step(to, way, dt);
                *now += dt;
            }
            m.pose().quad(HORIZON)
        };
        let check = |q: Quad, px: [f32; 6], at: f32| {
            for (i, a) in [q.left, q.right, q.near.0, q.near.1, q.far.0, q.far.1].into_iter().enumerate() {
                // In the first frames everything moves by more than that from one to the next.
                near(a, px[i], if at < 0.1 { 60.0 } else { 36.0 }, &format!("at {at}, edge {i}"));
            }
        };
        let finder = Pose::flat(Rect::new(609.2 / PX, 315.8 / PX, 1226.5 / PX, 652.2 / PX));
        let rest = recorded(false)[0].sheets[0].pose.lifted(1.0);
        let (mut m, mut now) = (Motion::at(rest), 0.0);
        for (at, px) in [
            (0.039, [212.5, 468.2, 231.5, 435.7, 275.5, 453.0]),
            (0.072, [346.0, 732.0, 247.7, 532.7, 296.3, 535.2]),
            (0.172, [575.7, 1547.0, 285.0, 863.9, 316.9, 824.0]),
            (0.239, [596.5, 1717.7, 299.4, 929.3, 316.9, 907.0]),
            (0.272, [601.3, 1760.8, 304.0, 943.7, 316.9, 927.7]),
            (0.339, [606.0, 1805.4, 309.0, 959.6, 316.0, 953.0]),
        ] {
            check(step(&mut m, &finder, &OUT, &mut now, at), px, at);
        }
        // The first document of Pages goes the other way. It sets off a moment later.
        let pages = Pose::flat(Rect::new(362.0 / PX, 238.0 / PX, 1382.5 / PX, 748.5 / PX));
        let rest = Pose::standing(64.0 / PX, 285.8 / PX, small((1382.5 / PX, 748.5 / PX)), 1.0);
        near(rest.quad(HORIZON).right, 216.0, 5.0, "at the end");
        let (mut m, mut now) = (Motion::at(pages), 0.0);
        for (at, px) in [
            (0.030, [365.0, 1532.6, 216.4, 899.0, 253.0, 862.0]),
            (0.063, [376.0, 1314.0, 205.0, 801.7, 268.0, 760.0]),
            (0.230, [128.0, 352.0, 220.4, 400.0, 264.6, 417.8]),
        ] {
            check(step(&mut m, &rest, &IN, &mut now, at), px, at);
        }
        step(&mut m, &rest, &IN, &mut now, 1.4);
        assert_eq!(m.pose(), rest, "it arrives");
    }

    #[test]
    fn the_strip_slides_over_a_window_as_on_the_mac() {
        // How many pixels the right edge of the Finder still had to go, so long after 1:40.575.
        let to = recorded(true)[0].sheets[0].pose;
        let mut m = Motion::at(away(to));
        let mut now = 0.0;
        for (at, px) in [(0.058, 211.0), (0.092, 124.0), (0.158, 81.0), (0.192, 47.0), (0.225, 26.0), (0.258, 8.0), (0.292, 2.0)] {
            m.step(&to, &ALONG, at - now);
            now = at;
            near(to.cx - m.pose().cx, px, 44.0, &format!("at {at}"));
        }
    }

    #[test]
    fn a_change_of_mind_is_no_jump() {
        let (a, b) = (recorded(false)[0].sheets[0].pose, Pose::flat(Rect::new(400.0, 200.0, 900.0, 500.0)));
        let mut m = Motion::at(a);
        for _ in 0..12 {
            m.step(&b, &OUT, 0.007);
        }
        let before = m.pose();
        m.step(&a, &IN, 0.007);
        assert!((m.pose().cx - before.cx).abs() < 45.0, "{} {}", m.pose().cx, before.cx);
        for _ in 0..300 {
            m.step(&a, &IN, 0.007);
        }
        assert_eq!(m.pose(), a);
        assert!(!m.step(&a, &IN, 0.007), "and it rests");
    }

    #[test]
    fn a_narrow_window_far_away_keeps_its_shape_on_the_way() {
        let (a, b) = (recorded(false)[3].sheets[0].pose, Pose::flat(Rect::new(1200.0, 60.0, 200.0, 700.0)));
        let mut m = Motion::at(a);
        for _ in 0..80 {
            m.step(&b, &OUT, 0.007);
            let q = m.pose().quad(HORIZON);
            assert!(q.right - q.left > 60.0 && q.near.1 > q.near.0 && q.far.1 > q.far.0, "{q:?}");
        }
    }

    fn windows(all: &[(isize, &str)]) -> Vec<(isize, String)> {
        all.iter().map(|(id, p)| (*id, p.to_string())).collect()
    }

    fn strip(g: &Groups) -> Vec<Vec<isize>> {
        g.strip().iter().map(|g| g.windows.clone()).collect()
    }

    #[test]
    fn every_program_is_a_group_and_the_one_in_front_has_the_stage() {
        let g = Groups::begin(&windows(&[(1, "pages"), (2, "finder"), (3, "pages"), (4, "notes")]));
        assert_eq!((g.stage(), strip(&g)), (&[1, 3][..], vec![vec![2], vec![4]]));
        assert!(Groups::begin(&[]).stage().is_empty());
    }

    #[test]
    fn a_chosen_stack_and_the_stage_change_places() {
        // Scenes `stage2` and `stage3`: Pages takes the first place, then the Finder the second.
        let mut g = Groups::begin(&windows(&[(1, "pages"), (2, "finder"), (3, "notes"), (4, "mail")]));
        let first = g.strip()[0].id;
        assert!(g.choose(first) && !g.choose(first));
        assert_eq!((g.stage(), strip(&g)), (&[2][..], vec![vec![1], vec![3], vec![4]]));
        assert!(g.choose(g.strip()[1].id));
        assert_eq!((g.stage(), strip(&g)), (&[3][..], vec![vec![1], vec![2], vec![4]]));
    }

    #[test]
    fn what_comes_to_the_front_by_other_means_takes_the_stage() {
        let mut g = Groups::begin(&windows(&[(1, "a"), (2, "b"), (3, "b"), (4, "c")]));
        assert!(g.show(3));
        assert_eq!((g.stage(), strip(&g)), (&[3, 2][..], vec![vec![1], vec![4]]));
        assert!(!g.show(3) && g.show(2) && g.stage() == [2, 3]);
        // A program that was not there: what was in front goes to the lowest place.
        let all = windows(&[(5, "d"), (2, "b"), (3, "b"), (1, "a"), (4, "c")]);
        assert!(g.look(&all, 5) && !g.look(&all, 5));
        assert_eq!((g.stage(), strip(&g)), (&[5][..], vec![vec![1], vec![4], vec![2, 3]]));
        // Another window of one that waits brings all of it.
        assert!(g.look(&[windows(&[(6, "a")]), all].concat(), 6));
        assert_eq!((g.stage(), strip(&g)), (&[6, 1][..], vec![vec![5], vec![4], vec![2, 3]]));
    }

    #[test]
    fn a_window_that_nobody_looks_at_sends_nothing_away() {
        let mut g = Groups::begin(&windows(&[(1, "a"), (2, "b")]));
        assert!(g.look(&windows(&[(1, "a"), (2, "b"), (3, "c")]), 1));
        assert_eq!((g.stage(), strip(&g)), (&[1, 3][..], vec![vec![2]]));
        // It comes to the front a little later: then it was started by the user.
        assert!(g.part(3) && !g.part(3));
        assert_eq!((g.stage(), strip(&g)), (&[3][..], vec![vec![2], vec![1]]));
        g.clear();
        assert!(g.look(&windows(&[(1, "a"), (2, "b"), (3, "c"), (4, "d")]), 0));
        assert_eq!(g.stage(), [4]);
    }

    #[test]
    fn closed_windows_and_empty_groups_go() {
        let mut g = Groups::begin(&windows(&[(1, "a"), (2, "b"), (3, "c")]));
        assert!(g.look(&windows(&[(3, "c")]), 0));
        assert_eq!((g.stage(), strip(&g)), (&[][..], vec![vec![3]]));
        assert!(g.show(3) && g.strip().is_empty());
    }

    #[test]
    fn the_desktop_sends_the_stage_to_the_lowest_place() {
        let mut g = Groups::begin(&windows(&[(1, "notes"), (2, "pages"), (3, "photos")]));
        assert!(g.clear() && !g.clear());
        assert_eq!((g.stage(), strip(&g)), (&[][..], vec![vec![2], vec![3], vec![1]]));
    }

    #[test]
    fn a_document_moves_to_another_group_and_back() {
        // Scene `stage4`: one document of Pages joins Notes, the others stay.
        let mut g = Groups::begin(&windows(&[(1, "notes"), (2, "pages"), (3, "pages"), (4, "finder")]));
        assert!(g.add(2) && !g.add(2));
        assert_eq!((g.stage(), strip(&g)), (&[2, 1][..], vec![vec![3], vec![4]]));
        // `stage5`: both go together.
        g.choose(g.strip()[1].id);
        assert_eq!((g.stage(), strip(&g)), (&[4][..], vec![vec![3], vec![2, 1]]));
        g.show(1);
        assert!(g.take_out(2) && !g.take_out(2));
        assert_eq!((g.stage(), strip(&g)), (&[1][..], vec![vec![2, 3], vec![4]]), "next to the others of its program");
        assert!(g.take_out(1) && g.stage().is_empty());
        assert_eq!(strip(&g), [vec![2, 3], vec![4], vec![1]]);
        assert!(g.add(4) && g.stage() == [4]);
    }

    #[test]
    fn there_are_as_many_stacks_as_there_is_room_for() {
        let groups: Vec<Group> = (1..=12).map(group).collect();
        let members = |i: usize| vec![Member { id: i as isize, program: "p", size: (900.0, 560.0) }];
        let all = lay_out(&groups.iter().enumerate().map(|(i, g)| (g, members(i))).collect::<Vec<_>>(), AREA, false);
        // The ones used last, still in the order of their places.
        assert_eq!(all.iter().map(|s| s.group).collect::<Vec<_>>(), [7, 8, 9, 10, 11, 12]);
        for s in &all {
            let b = s.sheets[0].pose.quad(HORIZON).bounds();
            assert!(b.y > AREA.y && b.bottom() < AREA.bottom());
        }
        for w in all.windows(2) {
            assert!(w[0].sheets[0].pose.quad(HORIZON).near.1 + 20.0 < w[1].sheets[0].pose.quad(HORIZON).near.0);
        }
        // Windows of any shape have a sheet that fits.
        for size in [(100.0, 60.0), (60.0, 1200.0), (2500.0, 1400.0), (3000.0, 50.0), (0.0, 0.0)] {
            let (w, h) = small(size);
            assert!(w <= WIDEST + 0.1 && h <= MOST + 0.1 && w >= 0.0 && h >= 0.0, "{size:?}");
        }
    }

    #[test]
    fn a_click_finds_the_sheet_and_the_icon() {
        let all = recorded(false);
        let hit = |x: f32, y: f32| all.iter().find_map(|s| s.hit(x / PX, y / PX, HORIZON).map(|w| (s.group, w)));
        assert_eq!(hit(150.0, 300.0), Some((1, 0)));
        assert_eq!(hit(50.0, 280.0), Some((1, 1)), "the second one looks out from behind");
        assert_eq!(hit(30.0, 280.0), Some((1, 2)));
        assert_eq!(hit(16.0, 350.0), Some((1, 0)), "the icon");
        assert_eq!(hit(210.0, 235.0), None, "above the slope");
        assert_eq!(hit(120.0, 379.0), None, "between two stacks");
        assert_eq!(hit(180.0, 600.0), Some((3, 21)));
    }

    #[test]
    fn a_window_that_needs_the_room_sends_the_strip_away() {
        let all = recorded(false);
        let room = |r: Rect| has_room([r].into_iter(), &all, HORIZON);
        assert!(room(Rect::new(271.0, 178.0, 1036.0, 561.0)), "Pages");
        assert!(!room(Rect::new(0.0, 31.0, 1440.0, 779.0)), "Safari");
        assert!(room(Rect::new(20.0, 700.0, 300.0, 100.0)), "it is below all of them");
        assert!(room(Rect::new(-900.0, 100.0, 700.0, 500.0)), "that is on another display");
    }

    #[test]
    fn a_sheet_in_the_hand_grows_outside_of_the_strip() {
        let full = (1036.0, 561.0);
        let rest = recorded(false)[0].sheets[0].pose;
        let at = (100.0, 220.0);
        let mut c = Carried::new(rest, at, full, HORIZON);
        let (a, b) = (c.pose(at), rest);
        assert!((a.cx - b.cx).abs() < 0.01 && (a.mid - b.mid).abs() < 0.01, "nothing moves when it is taken");
        (0..100).for_each(|_| c.step(at, 0.007));
        let p = c.pose(at);
        assert!((p.high - small(full).1).abs() < 0.5 && p.tilt == 0.0);
        let at = (700.0, 420.0);
        (0..100).for_each(|_| c.step(at, 0.007));
        let p = c.pose(at);
        assert!((p.wide - full.0).abs() < 0.5 && Carried::is_home((100.0, 0.0)) && !Carried::is_home(at));
        // The same point of the window is still under the pointer, and it stays there when the window itself comes.
        let place = c.place(at, AREA);
        assert!((p.quad(HORIZON).left - place.x).abs() < 0.5 && (p.quad(HORIZON).near.0 - place.y).abs() < 0.5);
        assert!(c.place((900.0, 10.0), AREA).y >= AREA.y && c.place((3000.0, 900.0), AREA).x < AREA.right() - 100.0);
    }
}
