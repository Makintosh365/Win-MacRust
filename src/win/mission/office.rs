//! Finds out what belongs into the strip of Mission Control, and does what is asked for there: on a thread of its own,
//! because the shell answers when it gets round to it.
//!
//! What fills a display, and what two windows share, is no desktop of its own in Windows. It counts as one here: on the way
//! to the desktop such windows are put away (minimized, so that Windows can bring them back too), and with the picture in
//! the strip they come back.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::GUID;

use super::{Looks, View, frame_of};
use crate::gfx::canvas::Rect;
use crate::ui::mission::{Can, Desk, Kind, Sheet};
use crate::ui::t;
use crate::win::desks::{self, Desks};
use crate::win::{actions, apps, behind, split};

/// What a picture in the strip leads to. `desk` is the desktop on which it is, counted from the left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Without an id there has never been a second one.
    Desktop { id: Option<GUID>, desk: usize },
    Full { window: isize, desk: usize },
    Pair { ground: isize, desk: usize },
}

impl Target {
    pub fn desk(&self) -> usize {
        match *self {
            Target::Desktop { desk, .. } | Target::Full { desk, .. } | Target::Pair { desk, .. } => desk,
        }
    }

    /// Whether this is what fills the display with that window: itself, or the ground of two.
    pub fn is(&self, stage: isize) -> bool {
        matches!(*self, Target::Full { window: w, .. } | Target::Pair { ground: w, .. } if w == stage)
    }
}

/// Everything in the strip of a display, from left to right, and which of it is shown.
#[derive(Clone, Default)]
pub struct Around {
    pub desks: Vec<Desk>,
    pub targets: Vec<Target>,
    pub current: usize,
    pub can: Can,
}

/// Orders name desktops by their ids, and carry the key of the picture for the answer.
pub enum Order {
    /// For a display and the window that fills it now, or zero. The number comes back with the answer.
    Look(u32, View, isize, Looks),
    Add,
    Remove { id: GUID, heir: GUID, keys: (u32, u32) },
    Shift { id: GUID, to: usize },
    Send { window: isize, id: GUID, key: u32 },
    /// To another desktop, which is so many further to the right.
    Go { id: Option<GUID>, by: i32 },
}

pub enum Answer {
    Around(u32, Around),
    Added(GUID),
    Removed(u32, u32),
    Sent(isize, u32),
}

/// The way to that thread. It ends with it.
pub struct Office {
    orders: Sender<Order>,
    pub answers: Receiver<Answer>,
}

impl Office {
    pub fn open() -> Office {
        let (orders, asked) = channel::<Order>();
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let desks = Desks::new();
            while let Ok(o) = asked.recv() {
                let answer = match o {
                    Order::Look(turn, view, stage, looks) => Some(Answer::Around(turn, look(&desks, view, stage, &looks))),
                    Order::Add => desks.add().map(Answer::Added),
                    Order::Remove { id, heir, keys } => desks.remove(&id, &heir).then_some(Answer::Removed(keys.0, keys.1)),
                    Order::Shift { id, to } => {
                        desks.shift(&id, to);
                        None
                    }
                    Order::Send { window, id, key } => desks.send(window, &id).then_some(Answer::Sent(window, key)),
                    Order::Go { id, by } => {
                        if !id.is_some_and(|id| desks.go(&id)) {
                            actions::switch_desktop(by);
                        }
                        None
                    }
                };
                if answer.is_some_and(|a| tell.send(a).is_err()) {
                    return;
                }
            }
        });
        Office { orders, answers }
    }

    pub fn order(&self, o: Order) {
        let _ = self.orders.send(o);
    }
}

/// Windows that filled a display and were put away for the desktop, with that display and since when.
static PARKED: Mutex<Vec<(isize, RECT, Instant)>> = Mutex::new(Vec::new());

fn parked() -> MutexGuard<'static, Vec<(isize, RECT, Instant)>> {
    let mut p = PARKED.lock().unwrap_or_else(PoisonError::into_inner);
    // Whoever has brought one back otherwise, or closed it, has ended that. It takes a moment until it is minimized.
    p.retain(|(w, _, since)| unsafe { IsWindow(Some(HWND(*w as *mut _))).as_bool() && (IsIconic(HWND(*w as *mut _)).as_bool() || since.elapsed().as_millis() < 700) });
    p
}

/// Puts away what fills a display: the desktop comes to light.
pub fn park(t: &Target, view: View) {
    match *t {
        Target::Full { window, .. } => {
            let h = HWND(window as *mut _);
            if !unsafe { IsIconic(h) }.as_bool() {
                let _ = unsafe { ShowWindowAsync(h, SW_MINIMIZE) };
                let mut all = parked();
                all.retain(|p| p.0 != window);
                all.push((window, view.area, Instant::now()));
            }
        }
        Target::Pair { ground, .. } => {
            split::park(ground);
        }
        Target::Desktop { .. } => {}
    }
}

/// Brings it to the front again.
pub fn bring(t: &Target) {
    match *t {
        Target::Full { window, .. } => actions::activate(&[window]),
        Target::Pair { ground, .. } => {
            split::bring(ground);
        }
        Target::Desktop { .. } => {}
    }
}

fn covers(r: &RECT, a: &RECT) -> bool {
    r.left <= a.left && r.top <= a.top && r.right >= a.right && r.bottom >= a.bottom
}

/// The windows that fill a display each, and those that two share: none of them lies among the others. What only lies over
/// everything and shows nothing, as those of recorders do, fills nothing.
pub fn fills(window: isize, view: View) -> bool {
    let h = HWND(window as *mut _);
    split::is_half(window) || !unsafe { IsZoomed(h) }.as_bool() && behind::hides_the_wallpaper(h) && frame_of(h).is_some_and(|r| covers(&r, &view.area))
}

/// The name of the program a window belongs to.
fn program(h: HWND, looks: &Looks) -> Option<String> {
    let id = apps::id_of(h)?;
    Some(looks.get(&id).map(|l| l.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| apps::name_of(&id)))
}

fn look(desks: &Desks, view: View, stage: isize, looks: &Looks) -> Around {
    let here = |elsewhere: bool| -> Vec<isize> { apps::stacked(elsewhere).into_iter().filter(|w| !w.minimized && view.has(HWND(w.hwnd as *mut _))).map(|w| w.hwnd).collect() };
    let seen = here(false);
    let list = desks.list(&seen);
    let place = |w: isize| desks.of(w).and_then(|g| list.place_of(&g)).unwrap_or(list.current);
    let (w, h) = view.points();
    let sheet = |id: isize| {
        let hwnd = HWND(id as *mut _);
        let r = view.within(frame_of(hwnd)?);
        Some(Sheet { window: id, rect: Rect::new(r.x / w, r.y / h, r.w / w, r.h / h), icon: apps::id_of(hwnd).and_then(|i| looks.get(&i)?.icon.clone()) })
    };
    let whole = |id: isize| Sheet { window: id, rect: Rect::new(0.0, 0.0, 1.0, 1.0), icon: None };
    let others = if list.len() > 1 { here(true) } else { Vec::new() };
    let mut around = Around { can: Can { change: desks.is_able() }, ..Around::default() };
    let away: Vec<isize> = parked().iter().filter(|p| p.1 == view.area).map(|p| p.0).collect();
    let full: Vec<isize> = seen.iter().chain(&others).copied().filter(|w| fills(*w, view) && !split::is_half(*w)).chain(away).collect();
    let pairs: Vec<split::Pair> = split::all().into_iter().filter(|p| p.area == view.area).collect();
    for i in 0..list.len() {
        let id = list.ids.get(i).copied();
        let mut own: Vec<isize> = if i == list.current { seen.clone() } else { others.iter().copied().filter(|w| place(*w) == i).collect() };
        own.retain(|w| !fills(*w, view));
        around.desks.push(Desk { name: id.as_ref().and_then(desks::name_of), sheets: own.into_iter().filter_map(sheet).collect(), ..Desk::default() });
        around.targets.push(Target::Desktop { id, desk: i });
        if i == list.current {
            around.current = around.desks.len() - 1;
        }
        for w in full.iter().filter(|w| place(**w) == i) {
            let name = program(HWND(*w as *mut _), looks).unwrap_or_else(|| t("Полный экран", "Full Screen").into());
            around.desks.push(Desk { name: Some(name), kind: Kind::Full, sheets: vec![whole(*w)], key: 0 });
            around.targets.push(Target::Full { window: *w, desk: i });
        }
        for p in pairs.iter().filter(|p| place(p.halves[0]) == i) {
            let names: Vec<String> = p.halves.iter().filter_map(|w| program(HWND(*w as *mut _), looks)).collect();
            // Where they are minimized Windows does not say where they will be: as good as in the middle.
            let halves = p.halves.iter().enumerate().filter_map(|(n, w)| sheet(*w).filter(|_| !p.parked).or(Some(Sheet { rect: Rect::new(n as f32 * 0.503, 0.0, 0.497, 1.0), ..whole(*w) })));
            around.desks.push(Desk { name: Some(names.join(t(" и ", " & "))), kind: Kind::Pair, sheets: halves.collect(), key: 0 });
            around.targets.push(Target::Pair { ground: p.ground, desk: i });
        }
    }
    if let Some(i) = around.targets.iter().position(|t| stage != 0 && t.is(stage)) {
        around.current = i;
    }
    around
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_is_put_away_is_forgotten_when_it_is_gone() {
        // No window has these numbers.
        PARKED.lock().unwrap().extend([(11, RECT::default(), Instant::now()), (12, RECT::default(), Instant::now())]);
        assert!(parked().is_empty());
        assert!(!fills(11, View::main()));
    }

    /// What would be in the strip on this computer: only counts are printed. It changes nothing.
    /// `cargo test --profile quick --lib -- --ignored --nocapture what_the_strip_would_show`
    #[test]
    #[ignore = "depends on the computer"]
    fn what_the_strip_would_show() {
        let office = Office::open();
        let start = std::time::Instant::now();
        office.order(Order::Look(1, View::main(), 0, Looks::default()));
        let Ok(Answer::Around(1, a)) = office.answers.recv_timeout(std::time::Duration::from_secs(5)) else { panic!("no answer") };
        for d in a.desks.iter().filter(|d| d.kind == Kind::Full) {
            // Its class and not its title.
            let h = HWND(d.sheets[0].window as *mut _);
            let ex = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32);
            println!("{} fills the display, {:?}, hides the wallpaper: {}", apps::class_of(h), ex, behind::hides_the_wallpaper(h));
        }
        println!("after {:.1} ms: {:?}, now at {}, {:?}", start.elapsed().as_secs_f32() * 1000.0, a.desks.iter().map(|d| (d.kind, d.sheets.len())).collect::<Vec<_>>(), a.current, a.can);
    }
}
