//! The actions of Spotlight on Windows: what each of them comes to, timers and reminders for as long as Orchard runs, and
//! the notes in the corner that tell of them.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use super::actions::{self, Power};
use super::window::{self, Input, Layer};
use super::worker::Ask;
use super::{Desk, clips, controls, finder, full, held, system};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::{Backdrop, Pane};
use crate::ui::banner::{BLUR, Card, Hit};
use crate::ui::bar;
use crate::ui::deeds::tiles::Face;
use crate::ui::deeds::{Deed, LETTER, State, Task, mailto, title_of};
use crate::ui::finder::Job;
use crate::ui::t;

/// What an action comes to on this computer. Everything that happens is one of these, so that a test can look at it
/// without doing it.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// Opened by whatever program Windows has for it.
    Open(String),
    Keys(actions::Keys),
    Power(Power),
    Sound(bool),
    Dark(bool),
    Quiet(bool),
    EmptyBin,
    Write { folder: PathBuf, title: String, text: String },
    NewFolder { folder: PathBuf, name: String },
    /// A program with its arguments, in a window of its own.
    Run(&'static str, String),
    /// A note in the corner after so many seconds.
    Wait { wait: u32, timer: bool, text: String },
    Refuse(&'static str),
}

fn step_for(task: Task) -> Step {
    match task {
        Task::Mail { to, subject, text } => {
            let letter = mailto(&to, &subject, &text);
            if letter.len() > LETTER { Step::Refuse(t("Письмо слишком длинное.", "The letter is too long.")) } else { Step::Open(letter) }
        }
        Task::Remind { text, wait } => Step::Wait { wait, timer: false, text },
        Task::Timer { wait } => Step::Wait { wait, timer: true, text: String::new() },
        Task::Note { text, folder } => Step::Write { folder, title: title_of(&text), text },
        Task::Folder { name, folder } => Step::NewFolder { name: title_of(&name), folder },
        Task::Page(uri) => Step::Open(uri.into()),
        Task::Shot => Step::Keys(actions::SHOT),
        Task::Sound(on) => Step::Sound(on),
        Task::Dark(on) => Step::Dark(on),
        Task::Quiet(on) => Step::Quiet(on),
        Task::Lock => Step::Power(Power::Lock),
        Task::Sleep => Step::Power(Power::Sleep),
        // These two ask before they do it, as in the menu of the bar.
        Task::Restart => Step::Power(Power::Restart),
        Task::ShutDown => Step::Power(Power::ShutDown),
        Task::EmptyBin => Step::EmptyBin,
        // With /s everything between the first and the last quote is the line, whatever quotes are in it.
        Task::Run(line) => Step::Run("cmd.exe", format!("/s /k \"{line}\"")),
    }
}

/// Writes a text into a new file. Another one with that name stays what it is.
fn write_new(folder: &Path, title: &str, text: &str) -> std::io::Result<PathBuf> {
    for i in 1..1000 {
        let name = if i == 1 { format!("{title}.txt") } else { format!("{title} {i}.txt") };
        let path = folder.join(name);
        match std::fs::File::create_new(&path) {
            Ok(mut f) => {
                f.write_all(text.as_bytes())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// A moment by the clock on the wall, which anybody can set, and by the time since the computer was started. That one only
/// goes on, also while the computer sleeps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    wall: SystemTime,
    up: Duration,
}

impl Moment {
    fn now() -> Moment {
        Moment { wall: SystemTime::now(), up: Duration::from_millis(unsafe { GetTickCount64() }) }
    }

    fn after(self, seconds: u64) -> Moment {
        let wait = Duration::from_secs(seconds);
        Moment { wall: self.wall + wait, up: self.up + wait }
    }
}

/// Something that was asked for earlier and is told of later.
#[derive(Clone, Debug, PartialEq)]
struct Due {
    at: Moment,
    timer: bool,
    text: String,
    wait: u32,
}

impl Due {
    /// How long it still takes. A timer runs for so many minutes, whatever becomes of the clock; a reminder comes when the
    /// clock says so.
    fn left(&self, now: Moment) -> Duration {
        if self.timer { self.at.up.saturating_sub(now.up) } else { self.at.wall.duration_since(now.wall).unwrap_or_default() }
    }
}

/// What a click on a note does.
#[derive(Clone, Debug, PartialEq)]
enum Leads {
    Nowhere,
    Show(PathBuf),
}

#[derive(Clone)]
struct Told {
    face: Face,
    title: String,
    text: String,
    stays: bool,
    leads: Leads,
}

struct Shown {
    card: Card,
    told: Told,
    layer: Layer,
    canvas: Canvas,
    pane: Pane,
    pressed: Option<Hit>,
}

pub struct Host {
    due: Vec<Due>,
    shown: Vec<Shown>,
    /// The display they are on, for as long as there are any.
    display: usize,
    /// What could not be shown yet.
    waiting: Vec<Told>,
    told: (Sender<Told>, Receiver<Told>),
    /// The clipboard, if it is to be remembered.
    pub clips: Option<clips::Clips>,
}

/// The seconds since midnight.
fn midnight() -> u32 {
    let n = unsafe { GetLocalTime() };
    n.wHour as u32 * 3600 + n.wMinute as u32 * 60 + n.wSecond as u32
}

impl Host {
    pub fn new(keep_clips: bool) -> Host {
        Host { due: Vec::new(), shown: Vec::new(), display: 0, waiting: Vec::new(), told: channel(), clips: keep_clips.then(clips::Clips::start).flatten() }
    }

    /// Seconds until the first timer is over; reminders do not count.
    pub fn timer(&self) -> Option<f32> {
        let now = Moment::now();
        self.due.iter().filter(|d| d.timer).map(|d| d.left(now)).min().map(|l| l.as_secs_f32())
    }

    /// Forgets that timer.
    pub fn stop_timer(&mut self) {
        if let Some(i) = (0..self.due.len()).filter(|i| self.due[*i].timer).min_by_key(|i| self.due[*i].at.up) {
            self.due.remove(i);
        }
    }

    /// Takes out what is to be told of now, the oldest first.
    fn take_due(&mut self, now: Moment) -> Vec<Told> {
        let (mut ready, rest): (Vec<Due>, Vec<Due>) = std::mem::take(&mut self.due).into_iter().partition(|d| d.left(now).is_zero());
        self.due = rest;
        ready.sort_by_key(|d| d.at.up);
        ready.into_iter().map(note_for).collect()
    }
}

fn note_for(d: Due) -> Told {
    let deed = if d.timer { Deed::Timer } else { Deed::Reminder };
    let text = if d.timer { format!("{}: {}", t("Время вышло", "Time is up"), length(d.wait)) } else { d.text };
    Told { face: Face::Deed(deed, false), title: if d.timer { t("Таймер", "Timer") } else { t("Напоминание", "Reminder") }.into(), text, stays: true, leads: Leads::Nowhere }
}

/// How long something was, in short.
fn length(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let part = |n: u32, ru, en| (n > 0).then(|| format!("{n} {}", t(ru, en)));
    [part(h, "ч", "h"), part(m, "мин", "min"), part(s, "с", "s")].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn trouble(title: &str, text: String) -> Told {
    Told { face: Face::Line, title: title.into(), text, stays: false, leads: Leads::Nowhere }
}

/// Tells about something from another thread. `window` is the one that has to wake up.
fn teller(send: &Sender<Told>, window: isize) -> impl Fn(Told) + Send + 'static {
    let send = send.clone();
    move |told| {
        let _ = send.send(told);
        let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

fn run_program(file: &str, args: &str) {
    let (file, args, home) = (HSTRING::from(file), HSTRING::from(args), HSTRING::from(std::env::var_os("USERPROFILE").unwrap_or_default()));
    unsafe { ShellExecuteW(None, w!("open"), &file, &args, &home, SW_SHOWNORMAL) };
}

impl Desk {
    /// How things are now, for the names of the actions.
    pub(super) fn state_of_things(&self) -> State {
        State { loud: self.snapshot.volume.map(|v| v.is_some()), dark: self.snapshot.dark, quiet: self.controls.focus, now: midnight() }
    }

    pub(super) fn do_task(&mut self, task: Task) {
        let tell = teller(&self.deeds.told.0, self.dock_layer.id());
        match step_for(task) {
            Step::Open(what) => actions::open(what),
            Step::Keys(keys) => actions::press_later(keys),
            Step::Power(p) => actions::power(p),
            Step::Sound(on) => {
                let look = self.ask.clone();
                actions::aside(move || {
                    system::set_mute(!on);
                    // It looks at the sound again at once then.
                    let _ = look.send(Ask::Network);
                });
            }
            Step::Dark(on) => self.ask_control(controls::Ask::Dark(on)),
            Step::Quiet(on) => self.ask_control(controls::Ask::Focus(on)),
            Step::EmptyBin => self.ask_about_bin(),
            Step::Write { folder, title, text } => actions::aside(move || {
                tell(match write_new(&folder, &title, &text) {
                    Ok(path) => Told { face: Face::Deed(Deed::Note, false), title: t("Заметка сохранена", "Note Saved").into(), text: path.to_string_lossy().into_owned(), stays: false, leads: Leads::Show(path) },
                    Err(e) => trouble(t("Заметка не сохранена", "Note Not Saved"), e.to_string()),
                });
            }),
            Step::NewFolder { folder, name } => {
                let window = self.dock_layer.id();
                actions::aside(move || {
                    let report = finder::work(window, Job::NewFolder { into: folder, name, with: Vec::new() });
                    tell(match (report.made.into_iter().next(), report.trouble) {
                        (Some(path), None) => Told { face: Face::Deed(Deed::Folder, false), title: t("Папка создана", "Folder Created").into(), text: path.to_string_lossy().into_owned(), stays: false, leads: Leads::Show(path) },
                        (_, why) => trouble(t("Папка не создана", "Folder Not Created"), why.unwrap_or_default()),
                    });
                });
            }
            Step::Run(program, args) => actions::aside(move || run_program(program, &args)),
            Step::Wait { wait, timer, text } => self.deeds.due.push(Due { at: Moment::now().after(wait as u64), timer, text, wait }),
            Step::Refuse(why) => tell(trouble(t("Не получилось", "That Did Not Work"), why.into())),
        }
    }

    /// Puts something that was copied earlier on the clipboard, and into the window that has the keyboard then.
    pub(super) fn paste_clip(&mut self, id: u64, into: HWND) {
        if !self.deeds.clips.as_ref().is_some_and(|c| c.put_back(id)) {
            // What is on the clipboard then is something else: that must not go anywhere.
            let tell = teller(&self.deeds.told.0, self.dock_layer.id());
            return tell(trouble(t("Не получилось", "That Did Not Work"), t("Буфер обмена занят другой программой.", "Another program is using the clipboard.").into()));
        }
        let window = into.0 as isize;
        actions::aside(move || {
            // The keyboard goes back to that window first, and nobody holds a key any more by then.
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(15));
                let free = ![VK_CONTROL, VK_SHIFT, VK_MENU].iter().any(|k| held(*k));
                if free && unsafe { GetForegroundWindow() }.0 as isize == window {
                    return actions::press(actions::PASTE);
                }
            }
        });
    }

    /// New notes come where the user is; one that finds others there stays with them.
    pub(super) fn display_of_notes(&self) -> usize {
        if self.deeds.shown.is_empty() { self.displays.bar } else { self.deeds.display }
    }

    /// Looks after timers and notes, on their display. Returns whether another frame is needed right away. While there are none this costs
    /// nothing: the clock wakes this thread once a second anyway.
    pub(super) fn run_deeds(&mut self, at: (f32, f32), dt: f32) -> bool {
        let ready = self.deeds.take_due(Moment::now());
        // A test must not be heard.
        if !ready.is_empty() && !cfg!(test) {
            unsafe {
                let _ = PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
            }
        }
        self.deeds.waiting.extend(ready);
        let told = self.deeds.waiting.len();
        self.deeds.waiting.extend(self.deeds.told.1.try_iter());
        if self.deeds.waiting.len() > told {
            // A folder that was made here can be taken back in the finder.
            self.finder.iter().for_each(|f| f.read_diary());
        }
        // A game keeps the screen for itself; what there is to tell waits until it is over.
        if !self.deeds.waiting.is_empty() && !full::is_alone_on(self.display().id) {
            self.deeds.display = self.displays.here();
            for told in std::mem::take(&mut self.deeds.waiting) {
                self.show_note(told);
            }
        }
        let (k, origin) = (self.k, self.origin);
        let mut busy = false;
        let mut top = bar::HEIGHT + 10.0;
        for s in &mut self.deeds.shown {
            // Nobody tells when the pointer leaves: it is looked after while it is there.
            s.card.point(at);
            if !s.card.is_leaving() {
                s.card.move_to(top);
                top = s.card.below();
            }
            busy |= s.card.is_busy();
            let (new, moved) = s.card.step(dt);
            let win = s.card.window();
            let (x, y) = ((win.x * k).round() as i32 + origin.0, (win.y * k).round() as i32 + origin.1);
            if new {
                s.card.paint(&mut s.canvas, &mut self.text, &s.pane, k);
            }
            if new || moved {
                // On its way it must not be seen on a display to the right of this one.
                let over = (x + s.canvas.w - origin.0 - self.screen.0).clamp(0, s.canvas.w);
                s.layer.show_columns(&s.canvas, x, y, 0, s.canvas.w - over);
            }
        }
        self.deeds.shown.retain(|s| !s.card.gone());
        busy
    }

    fn show_note(&mut self, told: Told) {
        let k = self.k;
        let top = self.deeds.shown.iter().rfind(|s| !s.card.is_leaving()).map_or(bar::HEIGHT + 10.0, |s| s.card.below());
        let card = Card::new(told.face, told.title.clone(), &told.text, told.stays, self.snapshot.dark, self.points().0, top, &mut self.text);
        let win = card.home();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let (x, y) = self.corner(win);
        let shot = window::capture(x, y, w, h);
        let pane = card.pane(&Backdrop::new(w as usize, h as usize, &shot, BLUR * k));
        if let Ok(layer) = Layer::new(w!("Orchard Note")) {
            self.deeds.shown.push(Shown { card, told, layer, canvas: Canvas::new(w, h), pane, pressed: None });
        }
    }

    /// The display is another one now, or its scale is: what is there is shown again in the right size.
    pub(super) fn renew_notes(&mut self) {
        let there = std::mem::take(&mut self.deeds.shown).into_iter().filter(|s| !s.card.is_leaving()).map(|s| s.told);
        self.deeds.waiting.extend(there);
    }

    /// How long the things that were asked for were to take.
    #[cfg(test)]
    pub(super) fn timers(&self) -> Vec<u32> {
        self.deeds.due.iter().map(|d| d.wait).collect()
    }

    pub(super) fn owns_note(&self, window: isize) -> bool {
        self.deeds.shown.iter().any(|s| s.layer.id() == window)
    }

    pub(super) fn on_note(&mut self, window: isize, input: Input, at: (f32, f32)) {
        let Some(s) = self.deeds.shown.iter_mut().find(|s| s.layer.id() == window) else { return };
        let hit = s.card.hit(at.0, at.1);
        match input {
            Input::LeftDown => s.pressed = hit,
            Input::LeftUp if s.pressed.take().is_some_and(|p| Some(p) == hit) => {
                s.card.go();
                s.layer.let_clicks_through();
                if let (Some(Hit::Body), Leads::Show(path)) = (hit, s.told.leads.clone()) {
                    self.show_file(&path);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for one test, away from everything that belongs to the user.
    struct Yard(PathBuf);

    impl Yard {
        fn new(name: &str) -> Yard {
            let p = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Yard(p)
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn every_action_comes_to_what_it_says() {
        let mail = Task::Mail { to: "anna@example.com".into(), subject: "Привет".into(), text: "Как дела?".into() };
        assert!(matches!(step_for(mail), Step::Open(s) if s.starts_with("mailto:anna@example.com?subject=%D0%9F") && s.contains("&body=")));
        let long = Task::Mail { to: "a@b.c".into(), subject: String::new(), text: "ы".repeat(2000) };
        assert!(matches!(step_for(long), Step::Refuse(_)));
        assert_eq!(step_for(Task::Sound(false)), Step::Sound(false));
        assert_eq!(step_for(Task::Page("ms-settings:sound")), Step::Open("ms-settings:sound".into()));
        assert_eq!(step_for(Task::Restart), Step::Power(Power::Restart));
        assert_eq!(step_for(Task::Shot), Step::Keys(actions::SHOT));
        // A line with quotes of its own gets through as it was written.
        assert_eq!(step_for(Task::Run("dir \"C:\\Program Files\" & echo ok".into())), Step::Run("cmd.exe", "/s /k \"dir \"C:\\Program Files\" & echo ok\"".into()));
        assert_eq!(step_for(Task::Folder { name: "a/b".into(), folder: "C:\\x".into() }), Step::NewFolder { folder: "C:\\x".into(), name: "a b".into() });
    }

    #[test]
    fn a_note_never_writes_over_another_one() {
        let y = Yard::new("note");
        let first = write_new(&y.0, "Купить молоко", "Купить молоко и хлеб").unwrap();
        let second = write_new(&y.0, "Купить молоко", "другое").unwrap();
        assert_eq!((first.file_name().unwrap(), second.file_name().unwrap()), ("Купить молоко.txt".as_ref(), "Купить молоко 2.txt".as_ref()));
        assert_eq!(std::fs::read_to_string(first).unwrap(), "Купить молоко и хлеб");
        assert!(write_new(&y.0.join("нет такой"), "а", "б").is_err());
    }

    #[test]
    fn what_was_asked_for_is_told_in_time_and_once() {
        let mut h = Host::new(false);
        let now = Moment::now();
        let at = |s| now.after(s);
        h.due = vec![Due { at: at(90), timer: true, text: String::new(), wait: 90 }, Due { at: at(30), timer: false, text: "Полить цветы".into(), wait: 30 }, Due { at: at(4000), timer: true, text: String::new(), wait: 3725 }];
        assert!(h.take_due(at(29)).is_empty());
        let texts = |h: &mut Host, s| h.take_due(at(s)).into_iter().map(|n| (n.title, n.text, n.stays)).collect::<Vec<_>>();
        // After a sleep both are over, and the earlier one is told first.
        assert_eq!(texts(&mut h, 100), [("Напоминание".to_string(), "Полить цветы".to_string(), true), ("Таймер".into(), "Время вышло: 1 мин 30 с".into(), true)]);
        assert!(h.take_due(at(3999)).is_empty());
        assert_eq!(texts(&mut h, 5000)[0].1, "Время вышло: 1 ч 2 мин 5 с");
        assert!(h.due.is_empty());
    }

    #[test]
    fn a_clock_that_is_set_changes_no_timer() {
        let now = Moment::now();
        let due = |timer| Due { at: now.after(600), timer, text: String::new(), wait: 600 };
        let (day, titles) = (Duration::from_secs(86400), |h: &mut Host, m: Moment| h.take_due(m).into_iter().map(|n| n.title).collect::<Vec<_>>());
        // Set back a day after a minute: the timer still ends in time, and the reminder is for a time of the clock.
        let mut h = Host::new(false);
        h.due = vec![due(true), due(false)];
        let set = |m: Moment| Moment { wall: m.wall - day, ..m };
        assert!(titles(&mut h, set(now.after(599))).is_empty());
        assert_eq!(titles(&mut h, set(now.after(601))), ["Таймер"]);
        // And forward: only the reminder is over.
        let mut h = Host::new(false);
        h.due = vec![due(true), due(false)];
        assert_eq!(titles(&mut h, Moment { wall: now.wall + day, up: now.up + Duration::from_secs(60) }), ["Напоминание"]);
    }
}
