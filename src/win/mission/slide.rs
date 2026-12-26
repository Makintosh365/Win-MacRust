//! The way to another desktop, or to what fills one: this one leaves to the side and the other one comes after it, with a
//! black gap between them (scenes 125 and 126). Only pictures move, on a stage of their own. Behind it Windows changes the
//! desktop, or the windows change places.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::office::{self, Office, Order, Target};
use super::{Stage, Thumb, View, blacken, pixels};
use crate::gfx::canvas::Rect;
use crate::ui::mission::Slide;
use crate::win::actions;

/// What Windows needs for a desktop that it is asked for by keys, and otherwise.
const BY_KEYS: Duration = Duration::from_millis(650);
/// Pictures of the display for which the stage stays when everything has arrived.
const COVER: u8 = 3;

/// One of the two: with the wallpaper or black, and the windows in points of the display, the one in front first.
#[derive(Clone, Default)]
pub struct Pane {
    pub paper: bool,
    pub windows: Vec<(isize, Rect)>,
}

/// Where the way leads, and what is there.
#[derive(Clone)]
pub struct Way {
    pub from: Target,
    pub to: Target,
    /// So many desktops further to the right.
    pub by: i32,
    /// Everything else in the strip.
    pub all: Vec<Target>,
    /// The windows on the desktop where it ends.
    pub windows: Vec<isize>,
}

pub struct Passage {
    slide: Slide,
    view: View,
    way: Way,
    panes: [Vec<(Thumb, Rect)>; 2],
    stage: Stage,
    /// The wallpaper lies on this one, which is below.
    _paper: Option<Stage>,
    began: Instant,
    state: State,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Begins,
    Goes,
    /// The windows of another desktop are there only now.
    Arrived,
    Covers(u8),
}

impl Passage {
    /// The panes are the desktop that leaves and the one that comes. `paper` is a window with the picture of the desktop on it, as large as the display. It may be hidden.
    pub fn new(view: View, above: HWND, paper: HWND, keep: Option<Stage>, panes: [Pane; 2], right: bool, way: Way) -> Option<Passage> {
        let stage = Stage::new(view.area, above).ok()?;
        blacken(stage.hwnd, view.size());
        let whole = Rect::new(0.0, 0.0, view.points().0, view.points().1);
        let pane = |p: Pane| -> Vec<(Thumb, Rect)> {
            let ground = p.paper.then(|| Thumb::new(stage.hwnd, paper.0 as isize)).flatten().map(|t| (t, whole));
            ground.into_iter().chain(p.windows.into_iter().rev().filter_map(|(w, r)| Some((Thumb::new(stage.hwnd, w)?, r)))).collect()
        };
        let mut p = Passage { slide: Slide::new(view.points().0, right), view, way, panes: panes.map(pane), stage, _paper: keep, began: Instant::now(), state: State::Begins };
        p.place();
        p.stage.reveal();
        Some(p)
    }

    pub fn leads_to_full(&self) -> bool {
        !matches!(self.way.to, Target::Desktop { .. })
    }

    pub fn window(&self) -> HWND {
        self.stage.hwnd
    }

    fn place(&mut self) {
        let ((w, h), k) = (self.view.size(), self.view.k);
        let display = Rect::new(0.0, 0.0, w as f32, h as f32);
        let (a, b) = self.slide.places();
        for (pane, x) in self.panes.iter().zip([a, b]) {
            // The pictures of one desktop end where it does, also when a window reaches beyond.
            let x = (x * k).round();
            let own = Rect::new(x.max(0.0), 0.0, ((x + display.w).min(display.w) - x.max(0.0)).max(0.0), display.h);
            for (t, r) in pane {
                t.put_within(pixels(*r, k).shift(x, 0.0), own, 1.0);
            }
        }
    }

    /// Moves it on. `false` when it is over.
    pub fn step(&mut self, office: &Office, dt: f32) -> bool {
        match self.state {
            State::Begins => {
                self.state = State::Goes;
                self.leave(office);
            }
            State::Goes => {
                let going = self.slide.step(dt);
                self.place();
                if !going && (!self.changes_desk() || self.began.elapsed() > BY_KEYS) {
                    self.state = State::Arrived;
                }
            }
            State::Arrived => {
                self.arrive();
                self.state = State::Covers(COVER);
            }
            State::Covers(0) => return false,
            State::Covers(n) => self.state = State::Covers(n - 1),
        }
        true
    }

    fn changes_desk(&self) -> bool {
        self.way.from.desk() != self.way.to.desk()
    }

    /// The first half of what happens behind the stage.
    fn leave(&self, office: &Office) {
        let w = &self.way;
        if self.changes_desk() {
            let id = w.all.iter().find_map(|t| if let Target::Desktop { id, desk } = t { (*desk == w.to.desk()).then_some(*id) } else { None }).flatten();
            office.order(Order::Go { id, by: w.by });
        } else {
            self.settle();
        }
    }

    fn arrive(&self) {
        if self.changes_desk() {
            self.settle();
        }
    }

    /// What fills the display comes to the front, or goes away when the desktop is wanted.
    fn settle(&self) {
        let w = &self.way;
        if let Target::Desktop { desk, .. } = w.to {
            w.all.iter().filter(|t| t.desk() == desk).for_each(|t| office::park(t, self.view));
            if let Some(first) = w.windows.first() {
                actions::activate(&[*first]);
            } else {
                // Else the keyboard would stay with a window that cannot be seen any more.
                let _ = unsafe { SetForegroundWindow(GetShellWindow()) };
            }
        } else {
            office::bring(&w.to);
        }
    }
}
