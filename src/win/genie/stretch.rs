//! A window that gets another size or place at one go. Programs cannot draw themselves anew for every picture of the
//! display: moved step by step they only managed every third one. So a photograph of the window glides there instead. The
//! window itself takes its new place at once, hidden behind that and behind a picture of what was there before, and has
//! all the time of the way to draw itself.

use super::*;
use crate::ui::snap::Glide;
use crate::win::{snap, window};

/// How long a photograph may take, before it is done without one.
const PATIENCE: Duration = Duration::from_millis(220);
/// Windows needs a moment until what was drawn is on the display.
const SHOWN: Duration = Duration::from_millis(16);
/// The least time a program gets to draw itself, and how long the photograph takes to give way to the window.
const DRAWS: Duration = Duration::from_millis(150);
const MELTS: f32 = 0.11;

pub(super) struct Stretch {
    id: isize,
    to: RECT,
    look: Look,
    area: RECT,
    glide: Glide,
    picture: Option<Picture>,
    /// What is seen in the new place now. Not needed if the window covers that already.
    before: Option<Picture>,
    wants_before: bool,
    /// The window only grows: wherever the photograph is, it covers it. Then nobody has to wait for that picture.
    grows: bool,
    stage: Option<Stage>,
    phase: Phase,
    asked: Instant,
    last: Instant,
}

#[derive(Clone, Copy)]
enum Phase {
    /// Pictures are still missing.
    Waits(Instant),
    /// The photograph lies on the window: nothing looks different yet.
    Covers(Instant),
    /// It is on its way.
    Glides(Veil),
    Melts(Instant),
}

/// How far the window itself is.
#[derive(Clone, Copy)]
enum Veil {
    /// Its new place is not hidden yet.
    Open,
    /// It is since then, or will be with the next picture of the display.
    Drawn(Instant),
    /// The window has been told to go there.
    Told(Instant),
}

/// What the screen showed in the new place of a window.
pub(super) type Before = (isize, Option<Picture>);

impl Stretch {
    /// The window has not been told yet that it may go. If nothing comes of this it has to hear so.
    fn is_waited_for(&self) -> bool {
        matches!(self.phase, Phase::Waits(_) | Phase::Covers(_) | Phase::Glides(Veil::Open | Veil::Drawn(_)))
    }

    pub(super) fn let_go(&self) {
        if self.is_waited_for() {
            snap::veiled(self.id, false);
        }
    }
}

fn holds(outer: RECT, inner: RECT) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

impl Keeper {
    /// `from` and `to` are what is seen of the window. `snap` hears when the window itself may go there, or that it has to
    /// do without us.
    pub(super) fn stretch(&mut self, id: isize, from: RECT, to: RECT) {
        self.stretches.retain(|s| s.id != id);
        if self.stretches.is_empty() && self.guests.is_empty() {
            self.look_after_card();
        }
        let display = display_of(from).zip(display_of(to)).filter(|(a, b)| a.rcMonitor == b.rcMonitor).map(|d| d.0.rcMonitor);
        let Some(display) = display.filter(|_| is_wanted() && id == self.front && !is_empty(to) && !is_overlapped(id, from)) else { return snap::veiled(id, false) };
        if self.guest(id).is_some() {
            self.leave(id);
        }
        if self.photograph(id, FRESH).is_none_or(|p| !is_as_large(p.size(), from)) {
            self.album.retain(|a| a.0 != id);
            self.shoot(id);
        }
        let wants_before = !holds(from, to);
        if wants_before {
            let (send, thread, device) = (self.send_before.clone(), unsafe { GetCurrentThreadId() }, self.card.painter.device.clone());
            std::thread::spawn(move || {
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
                let size = (to.right - to.left, to.bottom - to.top);
                let began = Instant::now();
                let mut px = window::capture(to.left, to.top, size.0, size.1);
                trace::note("another place: what was there", began);
                px.iter_mut().for_each(|p| p[3] = 255);
                let _ = send.send((id, Painter::upload(&device, size.0, size.1, &px).ok()));
                wake(thread);
            });
        }
        let k = unsafe { GetDpiForWindow(hwnd(id)) }.max(96) as f32 / 96.0;
        // Those with tabs in their title have a higher one.
        let tabs = matches!(apps::class_of(hwnd(id)).as_str(), "CabinetWClass" | "Notepad" | "Chrome_WidgetWin_1" | "CASCADIA_HOSTING_WINDOW_CLASS");
        let look = Look { strip: if tabs { 41.0 } else { 31.0 } * k, ..look_of(id) };
        let room = (look.reach + look.drop + look.grow).ceil() as i32 + 1;
        let area = RECT {
            left: (from.left.min(to.left) - room).max(display.left),
            top: (from.top.min(to.top) - room).max(display.top),
            right: (from.right.max(to.right) + room).min(display.right),
            bottom: (from.bottom.max(to.bottom) + room).min(display.bottom),
        };
        let now = Instant::now();
        self.stretches.push(Stretch { id, to, look, area, glide: Glide::new(rect(from), rect(to)), picture: None, before: None, wants_before, grows: holds(to, from), stage: None, phase: Phase::Waits(now), asked: now, last: now });
    }

    pub(super) fn take_before(&mut self, (id, before): Before) {
        if let Some(s) = self.stretches.iter_mut().find(|s| s.id == id && s.before.is_none()) {
            s.before = before;
        }
    }

    pub(super) fn step_stretches(&mut self) {
        for mut s in std::mem::take(&mut self.stretches) {
            if self.step_stretch(&mut s) {
                self.stretches.push(s);
            } else {
                s.let_go();
            }
        }
    }

    /// `false` when it is over, or cannot be done.
    fn step_stretch(&mut self, s: &mut Stretch) -> bool {
        let dt = s.last.elapsed().as_secs_f32().clamp(0.001, 0.03);
        if matches!(s.phase, Phase::Glides(_)) {
            trace::note("another place: between pictures", s.last);
        }
        s.last = Instant::now();
        match s.phase {
            Phase::Waits(since) => {
                let from = s.glide.rect();
                if s.picture.is_none() {
                    s.picture = self.photograph(s.id, FRESH).filter(|p| (p.size().0 as f32 - from.w).abs() < 25.0 && (p.size().1 as f32 - from.h).abs() < 25.0);
                    if s.picture.is_some() {
                        trace::note("another place: photograph", s.asked);
                        let began = Instant::now();
                        // It lies on the window from now on, while the rest is still on its way.
                        let Ok(stage) = Stage::new(&self.card, s.area, self.level(s.id, false)) else { return false };
                        appear(stage.window);
                        s.stage = Some(stage);
                        if !self.draw_stretch(s) {
                            return false;
                        }
                        s.phase = Phase::Covers(Instant::now());
                        trace::note("another place: stage", began);
                        return true;
                    }
                }
                since.elapsed() < PATIENCE
            }
            Phase::Covers(since) => {
                if s.wants_before && s.before.is_none() && !s.grows {
                    return since.elapsed() < PATIENCE;
                }
                if since.elapsed() >= SHOWN {
                    s.phase = Phase::Glides(Veil::Open);
                    trace::note("another place: until it moves", s.asked);
                }
                true
            }
            Phase::Glides(veil) => {
                let going = s.glide.step(dt);
                if !self.draw_stretch(s) {
                    return false;
                }
                match veil {
                    // At the end the photograph itself hides all of the new place.
                    Veil::Open if s.before.is_some() || !s.wants_before || !going => s.phase = Phase::Glides(Veil::Drawn(Instant::now())),
                    Veil::Drawn(since) if since.elapsed() >= SHOWN => {
                        s.phase = Phase::Glides(Veil::Told(Instant::now()));
                        snap::veiled(s.id, true);
                    }
                    Veil::Told(since) if !going && since.elapsed() >= DRAWS => match frame_of(s.id) {
                        // The program has a size of its own in mind.
                        Some(f) if f != s.to && since.elapsed() < DRAWS * 2 => {
                            s.to = f;
                            s.glide.turn(rect(f));
                        }
                        _ => s.phase = Phase::Melts(Instant::now()),
                    },
                    _ => {}
                }
                true
            }
            Phase::Melts(since) => {
                let left = 1.0 - since.elapsed().as_secs_f32() / MELTS;
                if let Some(stage) = &s.stage {
                    stage.fade(left);
                }
                if left <= 0.0 {
                    trace::note("another place: all in all", s.asked);
                }
                left > 0.0
            }
        }
    }

    fn draw_stretch(&mut self, s: &Stretch) -> bool {
        let (Some(stage), Some(picture)) = (&s.stage, &s.picture) else { return false };
        let began = Instant::now();
        let (a, p) = (s.area, &mut self.card.painter);
        let (size, origin) = ((a.right - a.left, a.bottom - a.top), (a.left, a.top));
        let shape = Shape::at_rest(s.glide.rect());
        let drawn = match s.before.as_ref().filter(|_| matches!(s.phase, Phase::Glides(..))) {
            Some(before) => {
                let plain = Look { strength: 0.0, reach: 1.0, drop: 0.0, grow: 0.0, strip: 0.0, ..s.look };
                p.draw(&stage.view, size, origin, &Shape::at_rest(rect(s.to)), before, &plain).and_then(|_| p.draw_over(&stage.view, size, origin, &shape, picture, &s.look))
            }
            None => p.draw(&stage.view, size, origin, &shape, picture, &s.look),
        };
        let shown = drawn.is_ok() && unsafe { stage.chain.Present(1, DXGI_PRESENT(0)).is_ok() };
        trace::note("another place: drawing", began);
        shown
    }
}
