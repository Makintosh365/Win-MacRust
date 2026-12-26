//! Spotlight: a field of glass in the upper middle of the screen that grows into a panel with what was found, or with
//! all programs.
//!
//! Sizes and times come from frames of macOS 26 that Apple has published. The field is 56 points high there, everything
//! else follows from that. As in those frames the round buttons only come out of the field for the pointer: whoever
//! types sees nothing but the field.

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::Arc;

use super::bar::HEIGHT as BAR;
use super::deeds::form::{self, Form, Known, Piece, What};
use super::deeds::tiles::{FLASH, Face, draw_thin};
use super::deeds::{self, Deed, State, Task};
use super::field::Field;
use super::find::{self, Name, Query, WORD};
use super::glyph::Glyph;
use super::motion::Spring;
use super::sign::Sign;
use super::t;
use crate::gfx::bitmap::{BODY, Bitmap};
use crate::gfx::canvas::{Canvas, Rect, Rgba, Shape, over};
use crate::gfx::glass::melt::{Flat, draw, keep_inside, straight};
use crate::gfx::glass::{Backdrop, Glass, Pane};
use crate::gfx::text::{Text, Weight};

/// The field with its buttons, or the panel.
const WIDTH: f32 = 640.0;
const HEIGHT: f32 = 56.0;
const RADIUS: f32 = HEIGHT * 0.5;
/// Between the field and the first button, and between two buttons.
const GAP: f32 = 10.0;
/// The panel with the programs, if the screen has room for it.
const TALL: f32 = 640.0;
/// Room around everything for the shadow, and below also for the lower edge, which swings past its place.
const SIDE: f32 = 40.0;
const ABOVE: f32 = 16.0;
const BELOW: f32 = 82.0;

/// Where the text begins, and how far the lines and headings stay from the edges.
const TEXT_AT: f32 = 60.0;
const INSET: f32 = 20.0;
const TEXT: f32 = 24.0;
const ROW: f32 = 56.0;
/// From the line under the field to the first row, with the kinds of things between them and without.
const CHIPS: f32 = 45.0;
const NO_CHIPS: f32 = 10.0;
const COLUMN: f32 = 120.0;
const COLUMNS: usize = 5;
/// A section with one row of programs, what every further row adds, and what comes before the first section.
const SECTION: f32 = 163.0;
const MORE_ROW: f32 = 110.0;
const FIRST: f32 = 11.0;
/// The side of the icons themselves; around them is the room for their shadow.
pub const BIG_ICON: f32 = 60.0;
pub const SMALL_ICON: f32 = 32.0;

/// Speed and damping of the edges: the lower one when results come and when they go or get fewer, the lower one with
/// all the programs, and the right one, which takes the buttons in.
const OPEN: (f32, f32) = (30.0, 0.80);
const SHUT: (f32, f32) = (18.0, 0.74);
const GRID: (f32, f32) = (19.0, 0.76);
const MERGE: (f32, f32) = (24.0, 0.82);
/// It comes and goes as Control Center does: no recording shows it.
const SHOW: f32 = 0.21;
const HIDE: f32 = 0.20;
const HIDE_FROM: f32 = 0.82;
/// How long what was found stays readable once the field is empty again, and once an action has taken its place.
const FADE: f32 = 0.15;
const FADE_FOR_FORM: f32 = 0.22;
/// What is suggested for a blank opens and goes with springs of its own (scenes 63 and 64).
const IDEAS: (f32, f32) = (23.0, 0.56);
const NO_IDEAS: (f32, f32) = (19.5, 0.66);
/// A search turns into an action (scenes 60 and 71), in seconds: when what was typed is gone, when the lower edge sets
/// off, between which times the icon and the words come, and when the caret is there.
const TYPED_GOES: f32 = 0.10;
const HOLD: f32 = 0.06;
const ICON_COMES: (f32, f32) = (0.07, 0.22);
const WORDS_COME: (f32, f32) = (0.23, 0.36);
const CARET_COMES: f32 = 0.40;
/// Something is turned round where it stands (scenes 175 and 176): its sign gets another colour, its name changes, and
/// the colour goes again. After that there is nothing left to see here.
const TINT: f32 = 0.10;
const RENAMED: f32 = 0.40;
const TINTED: f32 = 0.85;
const DONE: f32 = 1.0;
const SCROLL: f32 = 0.16;
const BLINK: f32 = 0.53;
const ACCENT: u32 = 0x2f7df6;

/// More than this of one kind is only shown when only that kind is asked for.
const MOST: [(Kind, usize); 5] = [(Kind::Sum, 1), (Kind::App, 6), (Kind::Deed, 4), (Kind::Page, 4), (Kind::File, 10)];
/// How well the two letters of an action fit it: better than any name.
const MEANT: u8 = 10;
/// How well a name fits that begins with what was typed, also with the other keyboard layout.
const BEGINS: u8 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    All,
    Apps,
    Files,
    Actions,
    /// What was copied last, if the user wants that to be kept.
    Clips,
}

/// Sections of the programs, in the order in which they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Internet,
    Work,
    Creative,
    Media,
    Develop,
    Games,
    Tools,
    Other,
}

impl Group {
    const EVERY: [Group; 8] = [Group::Internet, Group::Work, Group::Creative, Group::Media, Group::Develop, Group::Games, Group::Tools, Group::Other];

    fn title(self) -> &'static str {
        match self {
            Group::Internet => t("Интернет и общение", "Internet & Social"),
            Group::Work => t("Производительность", "Productivity"),
            Group::Creative => t("Творчество", "Creativity"),
            Group::Media => t("Развлечения", "Entertainment"),
            Group::Develop => t("Разработка", "Developer Tools"),
            Group::Games => t("Игры", "Games"),
            Group::Tools => t("Утилиты", "Utilities"),
            Group::Other => t("Другие программы", "Other"),
        }
    }
}

#[derive(Clone)]
pub struct App {
    /// What the Dock calls it.
    pub id: String,
    pub target: String,
    pub name: String,
    pub icon: Option<Arc<Bitmap>>,
    pub group: Group,
    /// How much it is used; 0 is not at all.
    pub used: f32,
    pub key: Name,
}

/// A page of the settings.
#[derive(Clone)]
pub struct Page {
    pub uri: &'static str,
    pub name: &'static str,
    /// Its name, and what else it may be looked for as.
    pub keys: Vec<Name>,
}

/// Everything that can be found without asking anybody. The programs are sorted by name.
#[derive(Clone, Default)]
pub struct Library {
    pub apps: Vec<App>,
    pub pages: Vec<Page>,
    /// The icons of the settings and of the calculator.
    pub gear: Option<Arc<Bitmap>>,
    pub sum: Option<Arc<Bitmap>>,
    /// The folders that everybody knows, by their names.
    pub places: Vec<(String, PathBuf)>,
}

/// Something that was copied.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: u64,
    /// The beginning of it, on one line.
    pub text: String,
    pub note: String,
    pub files: bool,
}

#[derive(Clone)]
pub struct File {
    pub path: String,
    pub name: String,
    pub note: String,
    pub folder: bool,
    pub icon: Option<Arc<Bitmap>>,
    pub key: Name,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Look for files with this in their name, or for the latest ones. The answer has to carry the number.
    Find(u64, String),
    App { id: String, target: String },
    Page(&'static str),
    File(String),
    /// Show where a file is.
    Reveal(String),
    Copy(String),
    Do(Task),
    /// Put something that was copied earlier into the window before.
    Clip(u64),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Enter,
    Escape,
    Tab,
    SelectAll,
    Copy,
    Cut,
    /// The views by their number.
    View(View),
}

/// The keys that are held down with another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Sum,
    App,
    Deed,
    Page,
    File,
    Clip,
    /// Something for a blank of an action.
    Idea,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Sum => t("Калькулятор", "Calculator"),
            Kind::App => t("Приложения", "Applications"),
            Kind::Deed => t("Действия", "Actions"),
            Kind::Page => t("Настройки", "Settings"),
            Kind::File => t("Файлы", "Files"),
            Kind::Clip => t("Буфер обмена", "Clipboard"),
            Kind::Idea => "",
        }
    }
}

/// What comes of choosing a row.
#[derive(Clone, Debug, PartialEq)]
enum Deal {
    Act(Act),
    /// An action, which may have to be asked about first.
    Deed(Deed),
    /// This goes into the blank.
    Pick(String),
    /// Do what the sentence says.
    Run,
}

#[derive(Clone)]
struct Row {
    kind: Kind,
    name: String,
    note: String,
    icon: Option<Arc<Bitmap>>,
    sign: Glyph,
    /// Drawn instead of an icon.
    face: Option<Face>,
    /// The letters that stand for it.
    key: &'static str,
    fit: u8,
    used: f32,
    deal: Deal,
}

impl Row {
    fn new(kind: Kind, name: String, note: &str, deal: Deal) -> Row {
        Row { kind, name, note: note.into(), icon: None, sign: Glyph::Page, face: None, key: "", fit: 0, used: 0.0, deal }
    }
}

/// Which section of the programs is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Suggested,
    Group(Group),
    /// All of them by name, or those that fit what was typed.
    Every,
}

#[derive(Clone, Debug)]
struct Section {
    part: Part,
    title: &'static str,
    /// What the words on the right do, if there is more than is shown.
    link: Option<&'static str>,
    y: f32,
}

/// A program in its place; `x` and `y` are the middle of its icon, counted from the line under the field.
#[derive(Clone, Debug)]
struct Place {
    app: usize,
    x: f32,
    y: f32,
}

/// What is below the field.
#[derive(Clone, Default)]
struct Body {
    rows: Vec<Row>,
    chips: Vec<Kind>,
    chosen: Option<Kind>,
    /// Stands where the kinds would be.
    heading: Option<&'static str>,
    sections: Vec<Section>,
    cells: Vec<Place>,
    /// The programs that the cells count.
    library: Arc<Library>,
    /// Instead of everything else.
    message: Option<&'static str>,
    height: f32,
    lit: Option<usize>,
    scroll: f32,
}

impl Body {
    fn len(&self) -> usize {
        self.rows.len().max(self.cells.len())
    }

    fn is_grid(&self) -> bool {
        !self.sections.is_empty()
    }

    fn app(&self, i: usize) -> Option<&App> {
        self.library.apps.get(self.cells.get(i)?.app)
    }

    /// Whether a place here has the same thing in it as one of another list.
    fn same(&self, i: usize, other: &Body, j: usize) -> bool {
        match (self.rows.get(i), other.rows.get(j)) {
            (Some(a), Some(b)) => a.deal == b.deal,
            _ => self.app(i).zip(other.app(j)).is_some_and(|(a, b)| a.target == b.target),
        }
    }

    /// Takes over the rows and becomes as high as they need it.
    fn fill(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.height = match self.rows.len() {
            0 => self.fixed() + 52.0,
            n => self.place(n - 1).bottom() + if self.fixed() > 0.0 { 8.0 } else { NO_CHIPS },
        };
    }

    /// Where the part begins that can be scrolled.
    fn fixed(&self) -> f32 {
        if self.heading.is_some() || !self.chips.is_empty() { CHIPS } else { 0.0 }
    }

    /// The place of a row or a program from the line under the field on, before it is scrolled.
    fn place(&self, i: usize) -> Rect {
        if let Some(c) = self.cells.get(i) {
            return Rect::new(c.x - 56.0, c.y - 38.0, 112.0, 98.0);
        }
        let first = if self.fixed() > 0.0 { CHIPS } else { NO_CHIPS };
        Rect::new(10.0, first + i as f32 * ROW, WIDTH - 20.0, ROW)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Text,
    Button(View),
    Chip(Kind),
    Item(usize),
    Link(usize),
    Sort,
    Blank(usize),
    /// The words at the end of an action.
    Said,
}

/// Something that was just turned round.
#[derive(Clone, Copy)]
struct Flash {
    deed: Deed,
    time: f32,
}

/// What was there before, while it fades.
struct Ghost {
    body: Body,
    /// How much of it is left, and how long all of it takes.
    left: f32,
    time: f32,
}

pub struct Spotlight {
    view: View,
    field: Field,
    library: Arc<Library>,
    files: Vec<File>,
    /// The number of the last question about files, and of the answer that is shown.
    asked: u64,
    heard: u64,
    body: Body,
    ghost: Option<Ghost>,
    /// The round buttons that there are.
    buttons: Vec<View>,
    /// Everything the actions are looked for as; nothing when the user wants none.
    deeds: Vec<(Deed, Vec<Name>)>,
    clips: Arc<Vec<Clip>>,
    /// What Windows says now, and what of that is shown.
    state: State,
    told: State,
    /// The action that has taken the place of the search, and the seconds since it has.
    form: Option<Form>,
    turn: f32,
    /// Whether the user wants to see what can be put into the blank.
    wants_ideas: bool,
    /// Whether the end of the sentence is there.
    ended: bool,
    flash: Option<Flash>,
    filter: Option<Kind>,
    unfolded: Vec<Part>,
    by_name: bool,
    left: f32,
    top: f32,
    tall: f32,
    /// How far the panel reaches below the field, in widths of the panel.
    height: Spring,
    /// 0 with the buttons next to the field, 1 when it has taken them in.
    width: Spring,
    glide: Spring,
    shown: Spring,
    /// Seconds since it was told to go, and how much of it was there then.
    closing: Option<(f32, f32)>,
    /// Where the pointer was last, and whether it has moved since something was typed.
    pointer: Option<(f32, f32)>,
    moved: bool,
    hover: Option<Spot>,
    pressed: Option<Spot>,
    /// Seconds since the last key: the caret stands still at first.
    idle: f32,
    /// A message wait may have crossed a blink before the next animation step.
    pending_blink: bool,
    only_blink: bool,
    /// How far a text that is too long for the field is pushed to the left.
    pushed: Cell<f32>,
    dirty: bool,
    acts: Vec<Act>,
}

/// Width of the field while so many buttons are next to it.
fn short(buttons: usize) -> f32 {
    WIDTH - buttons as f32 * (HEIGHT + GAP)
}

/// How far something has come that comes between two times.
fn between((from, to): (f32, f32), now: f32) -> f32 {
    let e = ((now - from) / (to - from)).clamp(0.0, 1.0);
    e * e * (3.0 - 2.0 * e)
}

impl View {
    fn title(self) -> &'static str {
        match self {
            View::All => t("Поиск в Spotlight", "Spotlight Search"),
            View::Apps => t("Приложения", "Apps"),
            View::Files => t("Файлы", "Files"),
            View::Actions => t("Действия", "Actions"),
            View::Clips => t("Буфер обмена", "Clipboard"),
        }
    }

    /// The number that opens it, together with Ctrl.
    fn number(self) -> &'static str {
        ["", "1", "2", "3", "4"][self as usize]
    }
}

impl Spotlight {
    /// `floor` is where the Dock begins: the panel stays above it where it can. `asked` is the number of the last
    /// question that anybody had about files.
    pub fn new(view: View, library: Arc<Library>, screen: (f32, f32), floor: f32, asked: u64) -> Spotlight {
        let tall = TALL.min(floor - BAR - 16.0).max(HEIGHT + 3.0 * ROW);
        let mut s = Spotlight {
            view,
            field: Field::default(),
            library,
            files: Vec::new(),
            asked,
            heard: asked,
            body: Body::default(),
            ghost: None,
            buttons: vec![View::Apps, View::Files, View::Actions],
            deeds: Deed::index(),
            clips: Arc::default(),
            state: State::default(),
            told: State::default(),
            form: None,
            turn: 0.0,
            wants_ideas: false,
            ended: false,
            flash: None,
            filter: None,
            unfolded: Vec::new(),
            by_name: false,
            left: ((screen.0 - WIDTH) * 0.5).round(),
            top: ((screen.1 - tall) * 0.5).min(floor - 8.0 - tall).max(BAR + 8.0).round(),
            tall,
            height: Spring::at(0.0),
            width: Spring::at(1.0),
            glide: Spring::at(0.0),
            shown: Spring::at(0.0),
            closing: None,
            pointer: None,
            moved: false,
            hover: None,
            pressed: None,
            idle: 0.0,
            pending_blink: false,
            only_blink: false,
            pushed: Cell::new(0.0),
            dirty: true,
            acts: Vec::new(),
        };
        s.refresh(false);
        s.ask();
        s
    }

    /// Says whether there are actions, what was copied last if that is kept, and how things are now.
    pub fn equip(&mut self, actions: bool, clips: Option<Arc<Vec<Clip>>>, state: State) {
        self.deeds = if actions { Deed::index() } else { Vec::new() };
        self.buttons = [(View::Apps, true), (View::Files, true), (View::Actions, actions), (View::Clips, clips.is_some())].into_iter().filter(|b| b.1).map(|b| b.0).collect();
        self.clips = clips.unwrap_or_default();
        (self.state, self.told) = (state, state);
        self.refresh(true);
    }

    /// Takes over how things are now.
    pub fn set_state(&mut self, state: State) {
        self.state = state;
        // What was just turned round keeps its name for a moment, as on a Mac.
        if self.told == state || self.flash.is_some_and(|f| f.time < RENAMED) {
            return;
        }
        let same = State { now: state.now, ..self.told } == state;
        let minute = self.told.now / 60 != state.now / 60;
        self.told = state;
        if let Some(f) = self.form.as_mut().filter(|_| minute) {
            f.refresh();
            self.dirty = true;
        }
        if !same {
            self.refresh(true);
        }
    }

    pub fn set_clips(&mut self, clips: Arc<Vec<Clip>>) {
        self.clips = clips;
        if self.view == View::Clips {
            self.refresh(true);
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn has_acts(&self) -> bool {
        !self.acts.is_empty()
    }

    pub fn asked(&self) -> u64 {
        self.asked
    }

    /// What has to be done since this was last called.
    pub fn acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    /// Asks for the files that belong to what is in the field now, if any do.
    fn ask(&mut self) {
        let typed = self.field.text().trim();
        if self.view == View::Files || self.view == View::All && !typed.is_empty() && (self.deeds.is_empty() || deeds::command_line(typed).is_none()) {
            self.asked += 1;
            self.acts.push(Act::Find(self.asked, typed.to_string()));
        }
    }

    /// Takes over an answer about files. One that is older than what is shown is thrown away.
    pub fn take(&mut self, number: u64, files: Vec<File>) {
        // The latest files are only right for as long as nothing is typed.
        if number < self.heard || number < self.asked && self.field.text().trim().is_empty() {
            return;
        }
        self.heard = number;
        self.files = files;
        self.refresh(true);
    }

    pub fn set_library(&mut self, new: Arc<Library>) {
        self.library = new;
        self.refresh(true);
    }

    pub fn set_view(&mut self, view: View) {
        if view != View::All && !self.buttons.contains(&view) {
            return;
        }
        if view != self.view || self.form.is_some() {
            self.view = view;
            self.form = None;
            self.filter = None;
            self.files.clear();
            self.typed();
        }
    }

    /// Works everything out again after a change of the question.
    fn typed(&mut self) {
        self.moved = false;
        self.ask();
        self.refresh(false);
    }

    // What there is to show

    /// Finds out what is below the field. With `keep` it is only a better answer to the same question.
    fn refresh(&mut self, keep: bool) {
        self.dirty = true;
        let old = std::mem::take(&mut self.body);
        let query = Query::new(self.field.text());
        self.body = match self.view {
            _ if self.form.is_some() => self.for_blank(),
            View::Apps => self.programs(&query),
            View::Clips => self.copied(&query),
            View::All if query.is_empty() => Body::default(),
            View::All | View::Files | View::Actions => self.found(&query),
        };
        if self.form.is_none() {
            let rows = !self.body.rows.is_empty();
            self.body.lit = (rows || !query.is_empty() && !self.body.cells.is_empty()).then_some(0);
        }
        if keep {
            // What was chosen stays that, wherever it is now: Enter may be on its way. Only the first of what was searched for
            // is lit because it is the best, and gives way to a better one.
            let best = self.form.is_none() && self.view != View::Clips && !query.is_empty();
            let body = &self.body;
            let lit = match old.lit {
                Some(0) if best && body.len() > 0 => Some(0),
                Some(l) => (0..body.len()).filter(|i| body.same(*i, &old, l)).min_by_key(|i| i.abs_diff(l)),
                None => None,
            };
            self.body.lit = lit.or(self.body.lit);
            self.body.scroll = old.scroll.min(self.furthest());
            if let Some(Spot::Item(i)) = self.pressed
                && !self.body.same(i, &old, i)
            {
                self.pressed = None;
            }
        } else {
            self.glide = Spring::at(0.0);
        }
        if self.body.height == 0.0 && old.height > 0.0 {
            let time = if self.form.is_some() && self.turn == 0.0 { FADE_FOR_FORM } else { FADE };
            self.ghost = Some(Ghost { body: Body { scroll: self.glide.value, ..old }, left: 1.0, time });
        } else if self.body.height > 0.0 {
            self.ghost = None;
        }
    }

    /// The actions that fit, and what was typed as a command line.
    fn doings(&self, query: &Query) -> Vec<Row> {
        let typed = self.field.text();
        let s = &self.told;
        let mut all = Vec::new();
        // A command of which a part is missing could do something else altogether.
        if let Some(line) = deeds::command_line(typed).filter(|_| !self.deeds.is_empty() && !self.field.is_cut()) {
            let deal = Deal::Act(Act::Do(Task::Run(line.into())));
            all.push(Row { face: Some(Face::Line), fit: MEANT, ..Row::new(Kind::Deed, line.into(), t("Выполнить как команду", "Run as a command"), deal) });
        }
        // A program that is really used and begins with these letters is what they have always meant.
        let rival = self.library.apps.iter().any(|a| a.used > 0.0 && query.fit(&a.key) >= Some(BEGINS));
        // Two letters are needed for one, and they have to begin a word: else there would be one among everything.
        let few = typed.trim().chars().count() < 2 && self.view == View::All;
        for (d, names) in self.deeds.iter().filter(|d| d.0.is_there(s) && !few) {
            let meant = d.is_meant(typed, s).then_some(if rival { WORD } else { MEANT });
            let named = deeds::fit(query, names).filter(|f| *f >= WORD);
            let Some(fit) = (if query.is_empty() { Some(1) } else { meant.max(named) }) else { continue };
            let on = !matches!(d.task(s), Some(Task::Sound(true) | Task::Dark(true) | Task::Quiet(true)));
            all.push(Row { face: Some(Face::Deed(*d, on)), key: d.key(s), fit, ..Row::new(Kind::Deed, d.name(s).into(), d.note(), Deal::Deed(*d)) });
        }
        all
    }

    fn copied(&self, query: &Query) -> Body {
        let row = |c: &Clip| Row { face: Some(if c.files { Face::Files } else { Face::Text }), ..Row::new(Kind::Clip, c.text.clone(), &c.note, Deal::Act(Act::Clip(c.id))) };
        let rows: Vec<Row> = self.clips.iter().filter(|c| query.is_empty() || query.fit(&Name::new(&c.text)).is_some()).map(row).collect();
        let mut body = Body { heading: Some(View::Clips.title()), ..Body::default() };
        if rows.is_empty() {
            body.message = Some(if self.clips.is_empty() { t("Пока ничего не скопировано", "Nothing Copied Yet") } else { t("Ничего не найдено", "No Results") });
        }
        body.fill(rows);
        body
    }

    /// What can be put into the blank of the action, or all of it once more as something to click on.
    fn for_blank(&self) -> Body {
        let mut body = Body::default();
        let Some(f) = &self.form else { return body };
        let known = self.known();
        let face = match f.blank().what {
            What::When | What::Span => Face::Clock,
            What::Place => Face::Place,
            _ => Face::Deed(Deed::Page, false),
        };
        let ideas = if self.wants_ideas { f.ideas(&known) } else { Vec::new() };
        if !ideas.is_empty() {
            // Enter takes the first one if there is no use for what is written, and else that.
            let typed = !f.blank().field.is_empty();
            body.lit = (typed && !f.is_fine(f.blank(), &known)).then_some(0);
            body.fill(ideas.into_iter().map(|i| Row { face: Some(face), ..Row::new(Kind::Idea, i.clone(), "", Deal::Pick(i)) }).collect());
        } else if self.ended && (f.lines == 1 || f.said.is_none()) {
            body.lit = Some(0);
            // Where the end of the sentence had no room for it, this says what will happen.
            let words = f.outcome(&known).filter(|_| f.said.is_none()).unwrap_or_default();
            body.fill(vec![Row { face: Some(Face::Deed(f.deed, false)), ..Row::new(Kind::Idea, f.deed.name(&self.told).into(), &words, Deal::Run) }]);
        }
        body
    }

    fn known(&self) -> Known<'_> {
        Known { places: &self.library.places, pages: &self.library.pages, now: self.told.now }
    }

    fn found(&mut self, query: &Query) -> Body {
        let mut all: Vec<Row> = Vec::new();
        let only_files = self.view == View::Files;
        if !only_files {
            all = self.doings(query);
        }
        if self.view == View::All {
            if let Some(v) = find::sum(self.field.text()) {
                let typed = self.field.text().trim();
                let comma = typed.contains(',') || !typed.contains('.') && t("ru", "en") == "ru";
                let result = find::number(v, comma);
                let note = t("Калькулятор • Enter скопирует", "Calculator • Enter copies");
                all.push(Row { icon: self.library.sum.clone(), sign: Glyph::Equals, fit: 9, ..Row::new(Kind::Sum, result.clone(), note, Deal::Act(Act::Copy(result))) });
            }
            for a in &self.library.apps {
                if let Some(fit) = query.fit(&a.key) {
                    let act = Act::App { id: a.id.clone(), target: a.target.clone() };
                    all.push(Row { icon: a.icon.clone(), sign: Glyph::Apps, fit, used: a.used, ..Row::new(Kind::App, a.name.clone(), t("Приложение", "Application"), Deal::Act(act)) });
                }
            }
            for p in &self.library.pages {
                if let Some(fit) = p.keys.iter().filter_map(|k| query.fit(k)).max() {
                    let note = t("Настройки Windows", "Windows Settings");
                    all.push(Row { icon: self.library.gear.clone(), sign: Glyph::Gear, fit, ..Row::new(Kind::Page, p.name.into(), note, Deal::Act(Act::Page(p.uri))) });
                }
            }
        }
        for f in self.files.iter().filter(|_| self.view != View::Actions) {
            // The answer may still be the one to the letters before: what does not fit any more goes at once.
            if let Some(fit) = if query.is_empty() { Some(1) } else { query.fit(&f.key) } {
                let sign = if f.folder { Glyph::Folder } else { Glyph::Page };
                all.push(Row { icon: f.icon.clone(), sign, fit, ..Row::new(Kind::File, f.name.clone(), &f.note, Deal::Act(Act::File(f.path.clone()))) });
            }
        }
        if !query.is_empty() {
            all.sort_by(|a, b| {
                let order = |r: &Row| (Reverse(r.fit == MEANT), Reverse(r.fit >= WORD), r.kind as u8, Reverse(r.fit));
                order(a).cmp(&order(b)).then(b.used.total_cmp(&a.used)).then_with(|| (a.name.chars().count(), &a.name).cmp(&(b.name.chars().count(), &b.name)))
            });
        }
        let mut body = Body::default();
        if self.view != View::All {
            body.heading = Some(if only_files && query.is_empty() { t("Недавние", "Recents") } else { self.view.title() });
            body.rows = all;
        } else {
            for (kind, _) in MOST {
                if all.iter().any(|r| r.kind == kind) {
                    body.chips.push(kind);
                }
            }
            self.filter = self.filter.filter(|f| body.chips.contains(f));
            body.chosen = self.filter;
            if body.chips.len() < 2 {
                body.chips.clear();
            }
            body.rows = match self.filter {
                Some(f) => all.into_iter().filter(|r| r.kind == f).collect(),
                None => {
                    // The best one stands first, then one kind after the other.
                    let best = (!all.is_empty()).then(|| all.remove(0));
                    let first = best.as_ref().map(|b| b.kind);
                    let room = |kind: Kind, most: usize| most - (first == Some(kind)) as usize;
                    let kinds = MOST.iter().flat_map(|(kind, most)| all.iter().filter(move |r| r.kind == *kind).take(room(*kind, *most)).cloned());
                    best.clone().into_iter().chain(kinds).collect()
                }
            };
        }
        if body.rows.is_empty() {
            let waits = self.view != View::Actions && (self.heard < self.asked || only_files && self.asked == 0);
            body.message = Some(if waits { t("Поиск…", "Searching…") } else { t("Ничего не найдено", "No Results") });
        }
        let rows = std::mem::take(&mut body.rows);
        body.fill(rows);
        body
    }

    fn programs(&self, query: &Query) -> Body {
        let apps = &self.library.apps;
        let mut body = Body { library: self.library.clone(), ..Body::default() };
        let mut y = FIRST;
        let mut add = |part: Part, title: &'static str, all: Vec<usize>, few: usize, body: &mut Body| {
            if all.is_empty() {
                return;
            }
            let open = self.unfolded.contains(&part);
            let link = match (all.len() > few, open) {
                (false, _) => None,
                (true, true) => Some(t("Свернуть", "Show Less")),
                (true, false) => Some(if part == Part::Suggested { t("Показать еще", "Show More") } else { t("Показать все", "Show All") }),
            };
            body.sections.push(Section { part, title, link, y });
            let shown = if open { all.len() } else { all.len().min(few) };
            for (i, app) in all[..shown].iter().enumerate() {
                let (column, row) = (i % COLUMNS, i / COLUMNS);
                body.cells.push(Place { app: *app, x: 80.0 + column as f32 * COLUMN, y: y + 79.6 + row as f32 * MORE_ROW });
            }
            y += SECTION + (shown.div_ceil(COLUMNS) - 1) as f32 * MORE_ROW;
        };
        if !query.is_empty() {
            let mut fit: Vec<(u8, usize)> = apps.iter().enumerate().filter_map(|(i, a)| Some((query.fit(&a.key)?, i))).collect();
            fit.sort_by(|a, b| b.0.cmp(&a.0).then(apps[b.1].used.total_cmp(&apps[a.1].used)));
            add(Part::Every, t("Найдено", "Results"), fit.into_iter().map(|f| f.1).collect(), usize::MAX, &mut body);
        } else {
            let mut used: Vec<usize> = (0..apps.len()).filter(|i| apps[*i].used > 0.0).collect();
            used.sort_by(|a, b| apps[*b].used.total_cmp(&apps[*a].used));
            used.truncate(3 * COLUMNS);
            add(Part::Suggested, t("Предложения", "Suggestions"), used, COLUMNS, &mut body);
            if self.by_name {
                add(Part::Every, t("Все приложения", "All Apps"), (0..apps.len()).collect(), usize::MAX, &mut body);
            } else {
                for g in Group::EVERY {
                    // What belongs nowhere is not hidden behind a link as well.
                    let few = if g == Group::Other { usize::MAX } else { COLUMNS };
                    add(Part::Group(g), g.title(), (0..apps.len()).filter(|i| apps[*i].group == g).collect(), few, &mut body);
                }
            }
        }
        body.height = y;
        if body.cells.is_empty() {
            body.message = Some(if apps.is_empty() { t("Список программ составляется…", "Looking for programs…") } else { t("Ничего не найдено", "No Results") });
            body.height = 52.0;
        }
        body
    }

    // Where things are

    /// How much higher than one line the sentence of an action is.
    fn extra(&self) -> f32 {
        self.form.as_ref().map_or(0.0, Form::extra)
    }

    /// Where what is below the field begins.
    fn line(&self) -> f32 {
        self.top + HEIGHT + self.extra()
    }

    /// How much of what is below the field can be seen at once.
    fn sight(&self) -> f32 {
        self.body.height.min(self.tall - HEIGHT - self.extra())
    }

    /// How far the panel is to reach below the field.
    fn goal(&self) -> f32 {
        self.sight() + self.extra()
    }

    fn furthest(&self) -> f32 {
        self.body.height - self.sight()
    }

    fn short(&self) -> f32 {
        short(self.buttons.len())
    }

    fn below(&self) -> f32 {
        self.height.value * WIDTH
    }

    /// The field, or the panel that it has become.
    fn plate(&self) -> Rect {
        // Springing back it may even get a little thinner than the field.
        let h = HEIGHT + self.below().max(-12.0);
        Rect::new(self.left, self.top, self.short() + (WIDTH - self.short()) * self.width.value, h)
    }

    /// How far the buttons have started to run into the field, from 0 to 1.
    fn melted(&self) -> f32 {
        let e = (self.width.value / 0.2).clamp(0.0, 1.0);
        e * e * (3.0 - 2.0 * e)
    }

    /// Where a button is now. On its way into the field it shrinks a little and comes closer.
    fn button(&self, i: usize) -> Rect {
        let e = self.width.value.clamp(0.0, 1.0);
        let closer = 1.0 - e * (0.97 - 0.6 * e);
        let r = RADIUS * (1.0 - 0.17 * self.melted());
        let x = self.left + self.short() + GAP + RADIUS + i as f32 * (HEIGHT + GAP) * closer;
        Rect::new(x - r, self.top + RADIUS - r, 2.0 * r, 2.0 * r)
    }

    /// The buttons that are not yet inside of the plate.
    fn buttons(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let end = self.plate().right();
        (0..self.buttons.len()).map(|i| (i, self.button(i))).filter(move |(_, r)| self.width.value < 0.9 && r.right() > end - 2.0)
    }

    /// The part of the screen the window has to cover: it stays the same while Spotlight is open.
    pub fn window(&self) -> Rect {
        Rect::new(self.left - SIDE, self.top - ABOVE, WIDTH + 2.0 * SIDE, ABOVE + self.tall + BELOW)
    }

    /// How many rows of the window can have anything in them, at `k` pixels per point.
    pub fn rows(&self, k: f32) -> i32 {
        let still = self.height.value == 0.0 && self.goal() == 0.0;
        let h = if still { ABOVE + HEIGHT + BELOW } else { self.window().h };
        (h * k).ceil() as i32
    }

    /// Whether a point is on the glass.
    pub fn inside(&self, x: f32, y: f32) -> bool {
        self.plate().contains(x, y) || self.buttons().any(|(_, r)| r.contains(x, y))
    }

    fn sort_button(&self) -> Option<Rect> {
        (self.view == View::Apps && self.field.is_empty()).then(|| Rect::new(self.left + WIDTH - 54.0, self.top + 12.0, 38.0, 32.0))
    }

    /// The kinds of what was found, each with its place.
    fn chips<'a>(&'a self, body: &'a Body, text: &mut Text) -> Vec<(Kind, Rect)> {
        let mut x = self.left + INSET;
        let place = |kind: &Kind| {
            let w = text.line(kind.title(), 14.5, Weight::Regular).width + 16.0;
            x += w + 8.0;
            (*kind, Rect::new(x - w - 8.0, self.line() + 10.6, w, 24.0))
        };
        body.chips.iter().map(place).collect()
    }

    fn link(&self, s: &Section) -> Rect {
        Rect::new(self.left + WIDTH - INSET - 110.0, self.line() + s.y + 3.0, 114.0, 26.0)
    }

    fn spot(&self, x: f32, y: f32, text: &mut Text) -> Option<Spot> {
        if let Some((i, _)) = self.buttons().find(|(_, r)| (x - r.cx()).hypot(y - r.cy()) <= r.w * 0.5) {
            return Some(Spot::Button(self.buttons[i]));
        }
        if !self.plate().contains(x, y) {
            return None;
        }
        if let Some(f) = self.form.as_ref().filter(|_| y < self.line()) {
            let (x, y) = (x - self.left, y - self.top);
            let said = f.said.filter(|r| self.ended && r.grow(6.0).contains(x, y));
            return f.hit(x, y).map(Spot::Blank).or(said.map(|_| Spot::Said));
        }
        if y < self.line() {
            return Some(if self.sort_button().is_some_and(|r| r.contains(x, y)) { Spot::Sort } else { Spot::Text });
        }
        if let Some((kind, _)) = self.chips(&self.body, text).into_iter().find(|(_, r)| r.contains(x, y)) {
            return Some(Spot::Chip(kind));
        }
        let line = self.line();
        if y < line + self.body.fixed() {
            return None;
        }
        let y = y + self.glide.value;
        if let Some(i) = self.body.sections.iter().position(|s| s.link.is_some() && self.link(s).contains(x, y)) {
            return Some(Spot::Link(i));
        }
        (0..self.body.len()).find(|&i| self.body.place(i).shift(self.left, line).contains(x, y)).map(Spot::Item)
    }

    // What the user does

    /// Follows the pointer; `held` is its left button. Only a pointer that moves lights anything: one that only lies
    /// there must not take the light away from the keys.
    pub fn point(&mut self, x: f32, y: f32, held: bool, text: &mut Text) {
        let before = self.pointer.replace((x, y));
        if before == Some((x, y)) || self.closing.is_some() {
            return;
        }
        if before.is_some_and(|(a, b)| (x - a).hypot(y - b) >= 1.0) && !self.moved {
            self.moved = true;
            self.dirty = true;
        }
        if before.is_none() {
            return;
        }
        if let Some(Spot::Text | Spot::Blank(_)) = self.pressed.filter(|_| held) {
            let at = self.letter_at(x, text);
            self.dirty |= at != self.line_of_text().caret();
            self.line_of_text_mut().put(at, true);
            self.idle = 0.0;
            return;
        }
        let at = self.spot(x, y, text);
        self.dirty |= at != self.hover;
        self.hover = at;
        if let Some(Spot::Item(i)) = at {
            self.dirty |= self.body.lit != Some(i);
            self.body.lit = Some(i);
        } else if self.body.is_grid() && self.field.is_empty() && self.body.lit.is_some() && matches!(before, Some((a, b)) if matches!(self.spot(a, b, text), Some(Spot::Item(_)))) {
            // Nothing is chosen among the programs until something is pointed at.
            self.body.lit = None;
            self.dirty = true;
        }
    }

    pub fn press(&mut self, x: f32, y: f32, shift: bool, text: &mut Text) {
        self.pressed = self.spot(x, y, text);
        self.dirty = true;
        if let Some(Spot::Blank(i)) = self.pressed
            && self.form.as_ref().is_some_and(|f| f.at != i)
        {
            self.go_to(i);
        }
        if let Some(Spot::Text | Spot::Blank(_)) = self.pressed {
            self.idle = 0.0;
            let at = self.letter_at(x, text);
            self.line_of_text_mut().put(at, shift);
        }
    }

    pub fn release(&mut self, x: f32, y: f32, held: Held, text: &mut Text) {
        self.dirty = true;
        let Some(spot) = self.pressed.take().filter(|p| self.spot(x, y, text) == Some(*p)) else { return };
        match spot {
            Spot::Text | Spot::Blank(_) => {}
            Spot::Said => self.run(),
            Spot::Button(view) => self.set_view(view),
            Spot::Chip(kind) => {
                self.filter = if self.filter == Some(kind) { None } else { Some(kind) };
                self.refresh(false);
            }
            Spot::Item(i) => self.open(i, held),
            Spot::Link(i) => {
                let Some(part) = self.body.sections.get(i).map(|s| s.part) else { return };
                match self.unfolded.iter().position(|p| *p == part) {
                    Some(n) => drop(self.unfolded.remove(n)),
                    None => self.unfolded.push(part),
                }
                self.refresh(true);
            }
            Spot::Sort => {
                self.by_name = !self.by_name;
                self.refresh(false);
            }
        }
    }

    /// The mouse wheel, in notches.
    pub fn wheel(&mut self, notches: f32) {
        self.body.scroll = (self.body.scroll - notches * 82.0).clamp(0.0, self.furthest());
        self.dirty = true;
    }

    /// Something was typed or pasted.
    pub fn insert(&mut self, new: &str) {
        if self.closing.is_none() {
            self.edit(|f| f.insert(new));
        }
    }

    /// Does something to the text; if that changed it, everything is looked for again.
    fn edit(&mut self, f: impl FnOnce(&mut Field)) {
        self.idle = 0.0;
        self.dirty = true;
        if let Some(form) = &mut self.form {
            if form.edit(f) {
                self.wants_ideas = true;
                self.rethink();
            }
            return;
        }
        let before = self.field.clone();
        f(&mut self.field);
        if self.field.is_cut() && deeds::command_line(self.field.text()).is_some() {
            self.field.refuse(before.clone());
        }
        if (self.field.text(), self.field.is_cut()) != (before.text(), before.is_cut()) {
            self.typed();
        }
    }

    /// The text that is written into now.
    fn line_of_text(&self) -> &Field {
        self.form.as_ref().map_or(&self.field, |f| &f.blank().field)
    }

    fn line_of_text_mut(&mut self) -> &mut Field {
        match &mut self.form {
            Some(f) => {
                f.refresh();
                &mut f.blanks[f.at].field
            }
            None => &mut self.field,
        }
    }

    // Actions

    /// Does an action, or asks first for what it has to know.
    fn start(&mut self, deed: Deed) {
        if let Some(f) = Form::new(deed) {
            (self.form, self.turn, self.wants_ideas, self.ended) = (Some(f), 0.0, false, false);
            self.idle = 0.0;
            self.refresh(false);
        } else if let Some(task) = deed.task(&self.told) {
            self.acts.push(Act::Do(task));
            // All the screen shows whether it is dark; whether there is a sound only this does.
            if deed.turns() && deed != Deed::Dark {
                self.flash = Some(Flash { deed, time: 0.0 });
            } else {
                self.acts.push(Act::Close);
            }
        }
    }

    /// Gives the action up and goes back to what was typed before.
    fn leave(&mut self) {
        self.form = None;
        self.field.put(usize::MAX, false);
        self.idle = 0.0;
        self.refresh(false);
    }

    /// Something in the sentence is another one now.
    fn rethink(&mut self) {
        let Some(f) = &self.form else { return };
        // The end that is there stays for as long as it is true.
        self.ended &= f.task(&self.known()).is_some();
        self.refresh(false);
    }

    fn go_to(&mut self, blank: usize) -> bool {
        let there = self.form.as_mut().is_some_and(|f| f.go(blank));
        if there {
            self.idle = 0.0;
            self.wants_ideas = true;
            self.rethink();
        }
        there
    }

    /// Does what the sentence says, or goes to the first blank that is still empty.
    fn run(&mut self) {
        let Some(f) = &self.form else { return };
        let known = self.known();
        match (f.task(&known), f.missing(&known)) {
            (Some(Task::Page(uri)), _) => self.acts.extend([Act::Page(uri), Act::Close]),
            (Some(task), _) => self.acts.extend([Act::Do(task), Act::Close]),
            (None, Some(i)) if i != f.at => drop(self.go_to(i)),
            _ => {}
        }
    }

    /// Puts a suggestion into the blank and goes on to the next one.
    fn pick(&mut self, what: &str) {
        let Some(f) = &mut self.form else { return };
        f.edit(|e| e.set(what));
        let next = f.at + 1;
        if !self.go_to(next) {
            self.idle = 0.0;
            self.rethink();
        }
    }

    /// The keys that mean something else while an action is there. Returns whether this was one.
    fn form_key(&mut self, key: Key, held: Held) -> bool {
        let Some(f) = &self.form else { return false };
        let (at, field) = (f.at, &f.blank().field);
        let (empty, start, end) = (field.is_empty(), field.caret() == 0 && field.selected().is_empty(), field.at_end());
        let lit = self.body.lit.and_then(|l| self.body.rows.get(l)).map(|r| r.deal.clone());
        match key {
            Key::Tab if !held.shift => drop(self.go_to(at + 1) || self.go_to(0)),
            Key::Tab if at > 0 => drop(self.go_to(at - 1)),
            Key::Tab | Key::Escape => self.leave(),
            Key::Enter => match lit {
                Some(Deal::Pick(what)) => self.pick(&what),
                _ => self.run(),
            },
            Key::Backspace if empty && at > 0 => {
                self.go_to(at - 1);
                self.line_of_text_mut().put(usize::MAX, false);
            }
            Key::Backspace if empty => self.leave(),
            Key::Left if start && at > 0 && !held.shift => {
                self.go_to(at - 1);
                self.line_of_text_mut().put(usize::MAX, false);
            }
            Key::Right if end && !held.shift => match lit {
                Some(Deal::Pick(what)) => self.edit(|e| e.set(&what)),
                _ => {
                    self.go_to(at + 1);
                }
            },
            // The arrow downwards asks for what there is.
            Key::Down if !self.wants_ideas => {
                self.wants_ideas = true;
                self.rethink();
            }
            _ => return false,
        }
        true
    }

    pub fn key(&mut self, key: Key, held: Held) {
        if self.closing.is_some() {
            return;
        }
        self.dirty = true;
        if self.form_key(key, held) {
            return;
        }
        // With a program lit the arrows walk over the grid.
        let walks = self.body.is_grid() && self.body.lit.is_some() && self.field.at_end() && !held.shift && !held.ctrl;
        let deed = self.body.lit.and_then(|l| self.body.rows.get(l)).and_then(|r| if let Deal::Deed(d) = r.deal { Some(d) } else { None });
        let finds = !self.field.is_empty() && deed.is_some_and(form::has);
        match key {
            Key::Left if walks => self.walk(-1, 0),
            Key::Right if walks => self.walk(1, 0),
            Key::Left => self.edit(|f| f.left(held.ctrl, held.shift)),
            Key::Right => match self.completion().filter(|c| c.1 && self.field.at_end()) {
                Some((name, _)) => self.edit(|f| f.set(&name)),
                None => self.edit(|f| f.right(held.ctrl, held.shift)),
            },
            Key::Home => self.edit(|f| f.put(0, held.shift)),
            Key::End => self.edit(|f| f.put(usize::MAX, held.shift)),
            Key::Up => self.walk(0, -1),
            Key::Down => self.walk(0, 1),
            Key::PageUp => self.walk(0, -self.page()),
            Key::PageDown => self.walk(0, self.page()),
            Key::Backspace if self.field.is_empty() => self.set_view(View::All),
            Key::Backspace => self.edit(|f| f.backspace(held.ctrl)),
            Key::Delete => self.edit(|f| f.delete(held.ctrl)),
            Key::Enter => {
                if let Some(i) = self.body.lit {
                    self.open(i, held);
                }
            }
            Key::Escape if self.field.is_empty() => self.acts.push(Act::Close),
            Key::Escape => self.edit(|f| f.set("")),
            // Tab turns the search into the action that was found.
            Key::Tab if finds && !held.shift => deed.into_iter().for_each(|d| self.start(d)),
            Key::Tab => {
                let order: Vec<View> = std::iter::once(View::All).chain(self.buttons.iter().copied()).collect();
                let now = order.iter().position(|v| *v == self.view).unwrap_or(0);
                self.set_view(order[(now + if held.shift { order.len() - 1 } else { 1 }) % order.len()]);
            }
            Key::SelectAll => self.edit(Field::select_all),
            Key::Copy | Key::Cut if self.line_of_text().selected().is_empty() => {}
            Key::Copy => self.acts.push(Act::Copy(self.line_of_text().selected().to_string())),
            Key::Cut => {
                self.acts.push(Act::Copy(self.line_of_text().selected().to_string()));
                self.edit(|f| f.insert(""));
            }
            Key::View(view) => self.set_view(if view == self.view { View::All } else { view }),
        }
    }

    fn page(&self) -> i32 {
        let step = if self.body.is_grid() { SECTION } else { ROW };
        ((self.sight() - self.body.fixed()) / step).floor().max(1.0) as i32
    }

    /// Moves the light by so many places.
    fn walk(&mut self, dx: i32, dy: i32) {
        let n = self.body.len();
        if n == 0 {
            return;
        }
        let to = match self.body.lit {
            None => (dx + dy > 0).then_some(0),
            Some(now) if !self.body.is_grid() => Some((now as i32 + dy).clamp(0, n as i32 - 1) as usize),
            Some(now) if dx != 0 => Some((now as i32 + dx).clamp(0, n as i32 - 1) as usize),
            Some(now) => {
                let (mut at, up) = (now, dy < 0);
                let mut out = false;
                for _ in 0..dy.abs() {
                    let cells = &self.body.cells;
                    let y = cells[at].y;
                    let next = if up { cells.iter().rev().find(|c| c.y < y - 1.0) } else { cells.iter().find(|c| c.y > y + 1.0) };
                    let Some(row) = next.map(|c| c.y) else {
                        out = up && dy == -1;
                        break;
                    };
                    let x = cells[at].x;
                    let nearest = (0..n).filter(|i| (cells[*i].y - row).abs() < 1.0).min_by(|a, b| (cells[*a].x - x).abs().total_cmp(&(cells[*b].x - x).abs()));
                    at = nearest.unwrap_or(at);
                }
                // From the first row it is only one step up to the field, where nothing is lit.
                if out && self.field.is_empty() { None } else { Some(at) }
            }
        };
        self.body.lit = to;
        if let Some(i) = to {
            let r = self.body.place(i);
            let (above, below) = if self.body.is_grid() { (if self.body.cells[i].y < SECTION { r.y } else { 30.0 }, 14.0) } else { (self.body.fixed() + if i == 0 { NO_CHIPS } else { 0.0 }, 8.0) };
            let most = self.furthest();
            let highest = r.y - above;
            let lowest = r.bottom() + below - self.sight();
            self.body.scroll = self.body.scroll.clamp(lowest.min(highest), highest.max(0.0)).clamp(0.0, most);
        } else {
            self.body.scroll = 0.0;
        }
    }

    /// Opens a row or a program, or shows where it is while Ctrl is held.
    fn open(&mut self, i: usize, held: Held) {
        let app = self.body.cells.get(i).and_then(|c| self.library.apps.get(c.app)).map(|a| Act::App { id: a.id.clone(), target: a.target.clone() });
        let act = match app.map(Deal::Act).or_else(|| self.body.rows.get(i).map(|r| r.deal.clone())) {
            Some(Deal::Act(act)) => act,
            Some(Deal::Deed(d)) => return self.start(d),
            Some(Deal::Pick(what)) => return self.pick(&what),
            Some(Deal::Run) => return self.run(),
            None => return,
        };
        self.acts.push(match act {
            Act::File(path) if held.ctrl => Act::Reveal(path),
            Act::App { id, .. } if held.ctrl && id.contains('\\') => Act::Reveal(id),
            act => act,
        });
        self.acts.push(Act::Close);
    }

    /// The name of what is lit, if it is to be shown behind what was typed, and whether it goes on with that.
    fn completion(&self) -> Option<(String, bool)> {
        let row = self.body.rows.get(self.body.lit?).filter(|r| !self.field.is_empty() && self.closing.is_none() && r.kind != Kind::Idea)?;
        if let Deal::Act(Act::Do(Task::Run(_))) = row.deal {
            return Some((t("Выполнить", "Run").into(), false));
        }
        let (typed, name) = (find::fold(self.field.text()), find::fold(&row.name));
        let goes_on = row.kind != Kind::Sum && name.starts_with(&typed) && row.name.chars().count() == name.chars().count();
        Some((row.name.clone(), goes_on))
    }

    pub fn close(&mut self) {
        if self.closing.is_none() {
            self.closing = Some((0.0, self.shown.value));
            (self.hover, self.pressed) = (None, None);
        }
    }

    pub fn is_closing(&self) -> bool {
        self.closing.is_some()
    }

    pub fn gone(&self) -> bool {
        self.closing.is_some_and(|c| c.0 >= HIDE)
    }

    // How it moves

    fn opacity(&self) -> f32 {
        self.closing.map_or(self.shown.value, |(t, from)| if t > 0.0 { from * HIDE_FROM * (1.0 - t / HIDE).max(0.0) } else { from })
    }

    fn caret_is_on(&self) -> bool {
        self.closing.is_none() && ((self.idle / BLINK) as u32).is_multiple_of(2) && (self.form.is_none() || self.turn >= CARET_COMES)
    }

    /// Gives the words of an action their places, if they have changed. Has to be called before `step`.
    pub fn arrange(&mut self, text: &mut Text) {
        if !self.form.as_ref().is_some_and(Form::is_stale) {
            return;
        }
        let before = self.extra();
        let outcome = self.form.as_ref().filter(|_| self.ended).and_then(|f| f.outcome(&self.known()));
        if let Some(f) = &mut self.form {
            let was = (f.lines, f.said.is_some());
            f.arrange(outcome.as_deref(), text);
            if was != (f.lines, f.said.is_some()) {
                self.refresh(true);
            }
        }
        // Another line is there at once, as on a Mac; what moves goes on moving.
        self.height.value += (self.extra() - before) / WIDTH;
        self.dirty = true;
    }

    /// The end of the sentence comes when nothing is written for a moment. With it the action stands below once more, in a
    /// single step (frame 462 of "Quick Keys").
    fn end_sentence(&mut self) -> bool {
        if self.ended || self.idle < form::SETTLE || self.turn < CARET_COMES || self.form.as_ref().is_none_or(|f| f.task(&self.known()).is_none()) {
            return false;
        }
        self.ended = true;
        let ideas = !self.body.rows.is_empty();
        if let Some(f) = &mut self.form {
            f.refresh();
        }
        if !ideas {
            self.refresh(true);
            self.height = Spring::at(self.goal() / WIDTH);
        }
        true
    }

    /// Goes on with what was just turned round. Returns whether it still is.
    fn step_flash(&mut self, dt: f32) -> bool {
        let Some(f) = &mut self.flash else { return false };
        let before = f.time;
        f.time += dt;
        let now = f.time;
        if before < RENAMED && now >= RENAMED {
            self.set_state(self.state);
        }
        if now >= DONE {
            self.flash = None;
            self.acts.push(Act::Close);
        }
        true
    }

    /// How much of the other colour the sign of an action has now.
    fn tint(&self, deed: Deed) -> f32 {
        self.flash.filter(|f| f.deed == deed).map_or(0.0, |f| between((0.0, TINT), f.time) * (1.0 - between((TINTED, DONE), f.time)))
    }

    /// Moves everything on. Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32) -> bool {
        self.only_blink = false;
        let mut busy = std::mem::take(&mut self.dirty);
        if let Some(c) = &mut self.closing {
            // It goes as it is: nothing in it moves any more.
            c.0 += dt;
            return true;
        }
        busy |= self.shown.step(1.0, SHOW, dt) | self.step_flash(dt) | self.end_sentence();
        if self.form.is_some() && self.turn < CARET_COMES {
            self.turn += dt;
            busy = true;
        }
        let goal = self.goal();
        let shuts = goal < self.below() - 1.0;
        let (speed, damping) = if self.form.is_some() && self.turn >= CARET_COMES {
            if shuts { NO_IDEAS } else { IDEAS }
        } else if shuts {
            SHUT
        } else if self.body.is_grid() {
            GRID
        } else {
            OPEN
        };
        // The list stays for a moment before it makes room for an action.
        if self.form.is_none() || self.turn >= HOLD {
            busy |= self.height.swing(goal / WIDTH, speed, damping, dt);
        }
        let short = self.moved && self.view == View::All && self.field.is_empty();
        busy |= self.width.swing(if short { 0.0 } else { 1.0 }, MERGE.0, MERGE.1, dt);
        busy |= self.glide.step(self.body.scroll, SCROLL, dt) && (self.glide.value - self.body.scroll).abs() > 0.05;
        if let Some(g) = &mut self.ghost {
            g.left -= dt / g.time;
            busy = true;
            if g.left <= 0.0 {
                self.ghost = None;
            }
        }
        let blink = std::mem::take(&mut self.pending_blink) | self.tick_idle(dt);
        self.only_blink = blink && !busy;
        busy || blink
    }

    fn tick_idle(&mut self, dt: f32) -> bool {
        let caret = self.caret_is_on();
        self.idle += dt;
        caret != self.caret_is_on()
    }

    /// The host waited for input instead of presenting animation frames.
    /// Only the caret and the pause at the end of a sentence kept time.
    pub fn waited(&mut self, seconds: f32) {
        self.pending_blink |= self.tick_idle(seconds);
    }
}

/// The glass in front of what was on the screen, and the colours that are readable on it.
pub struct Panes {
    pane: Pane,
    flat: Flat,
    dark: bool,
    /// The empty glass, which is most of the work and only drawn again when an edge has moved.
    ready: RefCell<(Vec<Rect>, i32, Canvas)>,
}

/// How far what is behind the glass is blurred, in points.
pub const BLUR: f32 = 36.0;

/// Clear enough that the colours behind it stay, but always light, or always dark with the dark theme. The light one
/// and the shadow follow what was measured on the frames (see the tests); of a dark one there are none.
fn glass(dark: bool) -> Glass {
    let light = Glass { bend: 14.0, depth: 10.0, saturation: 2.88, range: (0.804, 0.977), body: 0.90, limit: 1.0, rim: 0.95, shadow: 0.25, shadow_blur: 20.0, shadow_y: 25.0 };
    if dark { Glass { saturation: 1.9, range: (0.10, 0.25), body: 0.88, rim: 0.5, shadow: 0.34, ..light } } else { light }
}

impl Panes {
    /// `behind` is a picture of the part of the screen under `window()`, which is `w` times `h` pixels large.
    pub fn new(behind: &Backdrop, dark: bool, w: i32, h: i32) -> Panes {
        let pane = Pane::new(glass(dark), behind);
        Panes { flat: Flat::new(&pane, w, h), pane, dark, ready: RefCell::new((Vec::new(), 0, Canvas::new(w, h))) }
    }

    /// Puts the empty glass on a canvas: the plate first and then the buttons, which run into each other when they are
    /// `soft` or less apart.
    fn lay(&self, c: &mut Canvas, all: Vec<Rect>, soft: f32, rows: i32, k: f32) {
        let mut ready = self.ready.borrow_mut();
        let (old, known, glass) = &mut *ready;
        if *old != all || *known < rows {
            let (new, radius) = (all[0], RADIUS * k);
            // While only the lower and the right edge move, what is above and to the left of them is still right.
            let keep = match old.first() {
                Some(was) if (was.x, was.y) == (new.x, new.y) && was.h.min(new.h) > 2.0 * radius => {
                    let (_, last) = straight(Rect { h: was.h.min(new.h), ..new }, radius, 0.0);
                    let same = was.w == new.w && old.len() == 1 && all.len() == 1;
                    let nearest = old.iter().chain(&all).skip(1).map(|r| r.x).fold(was.right().min(new.right()), f32::min);
                    let drop = if same { 0.0 } else { soft + SIDE * k + 1.3 * radius };
                    ((last as i32).min(*known), if same { c.w } else { (nearest - drop) as i32 })
                }
                _ => (0, 0),
            };
            draw(glass, new, radius, &all[1..], soft, &self.pane, &self.flat, keep, rows, k);
            (*old, *known) = (all, rows);
        }
        let end = (rows * c.w) as usize;
        c.px[..end].copy_from_slice(&glass.px[..end]);
    }
}

/// The colours of what is on the glass.
#[derive(Clone, Copy)]
struct Inks {
    ink: Rgba,
    title: f32,
    note: f32,
    heading: f32,
    label: f32,
    hint: f32,
    sign: f32,
    line: f32,
    lit: f32,
    chip: Rgba,
    /// The ground of a blank, and of one that is only shown as what would come; and what is written in one that is not
    /// written into now.
    blank: Rgba,
    faint: Rgba,
    link: Rgba,
}

impl Inks {
    fn of(dark: bool) -> Inks {
        if dark {
            return Inks { ink: Rgba::WHITE, title: 0.94, note: 0.52, heading: 0.62, label: 0.88, hint: 0.36, sign: 0.80, line: 0.13, lit: 0.13, chip: Rgba::WHITE.alpha(0.12), blank: Rgba::WHITE.alpha(0.15), faint: Rgba::WHITE.alpha(0.07), link: Rgba::hex(0x6ab4ff) };
        }
        Inks { ink: Rgba::BLACK, title: 0.80, note: 0.36, heading: 0.54, label: 0.72, hint: 0.27, sign: 0.62, line: 0.13, lit: 0.10, chip: Rgba::WHITE.alpha(0.42), blank: Rgba::WHITE.alpha(0.62), faint: Rgba::WHITE.alpha(0.27), link: Rgba::hex(0x177ce0) }
    }
}

impl Spotlight {
    /// Update the same canvas and panes after each step that called for a
    /// redraw. Return the number of rows to present from the top. On a
    /// simple blink the glass, separator and results below the field stay put.
    pub fn paint_update(&self, c: &mut Canvas, text: &mut Text, panes: &Panes, k: f32) -> i32 {
        let rows = self.rows(k).min(c.h);
        if self.only_blink && !self.dirty && self.form.is_none() && self.ghost.is_none()
            && self.closing.is_none() && self.opacity() >= 1.0 && self.glide.value == self.body.scroll
            && rows == c.h && self.body.height > 0.0
        {
            let win = self.window();
            let top = ((self.line() - win.y) * k).round() as i32;
            let ready = panes.ready.borrow();
            if top > 0 && top < rows && ready.1 >= rows && ready.2.w == c.w {
                let end = (top * c.w) as usize;
                c.px[..end].copy_from_slice(&ready.2.px[..end]);
                // Clip all glyphs and the separator at the first results row.
                let height = std::mem::replace(&mut c.h, top);
                let mut b = Brush { c, text, k, origin: (win.x, win.y), there: 1.0 };
                self.paint_field(&mut b, &Inks::of(panes.dark), self.plate());
                c.h = height;
                return top;
            }
        }
        self.paint(c, text, panes, k);
        rows
    }

    /// Draws everything on the first `rows()` rows of a canvas that covers `window()` at `k` pixels per point.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, panes: &Panes, k: f32) {
        let win = self.window();
        let rows = self.rows(k).min(c.h);
        let plate = self.plate();
        let mut b = Brush { c, text, k, origin: (win.x, win.y), there: 1.0 };
        // Quarters of a pixel are fine enough, and what comes to rest is soon the same picture as before.
        let quarters = |r: Rect| {
            let q = |v: f32| (v * 4.0).round() * 0.25;
            let (x, y) = (q(r.x), q(r.y));
            Rect::new(x, y, q(r.right()) - x, q(r.bottom()) - y)
        };
        let all: Vec<Rect> = std::iter::once(plate).chain(self.buttons().map(|b| b.1)).map(|r| quarters(b.px(r))).collect();
        let (area, radius) = (all[0], (RADIUS * k).min(all[0].h * 0.5));
        panes.lay(b.c, all, 24.0 * self.melted() * k, rows, k);
        let inks = Inks::of(panes.dark);
        let line = self.line();
        let body = self.ghost.as_ref().map_or((&self.body, 1.0), |g| (&g.body, g.left.clamp(0.0, 1.0).powi(2)));
        if self.below() - self.extra() > 0.5 && body.0.height > 0.0 {
            b.there = body.1;
            let shift = if self.ghost.is_some() { body.0.scroll } else { self.glide.value };
            if body.0.is_grid() { self.paint_grid(&mut b, body.0, shift, &inks) } else { self.paint_rows(&mut b, body.0, shift, &inks) }
            let ready = panes.ready.borrow();
            let clip = |b: &mut Brush, y: f32| keep_inside(b.c, &ready.2, area, radius, ((y - win.y) * k).round(), k.max(1.0) * 0.8, rows);
            clip(&mut b, line + body.0.fixed().max(1.0));
            if body.0.fixed() > 0.0 {
                self.paint_kinds(&mut b, body.0, &inks);
                clip(&mut b, line);
            }
            b.there = 1.0;
        }
        // What was typed goes before the words of an action come.
        let old = if self.form.is_some() { 1.0 - between((0.0, TYPED_GOES), self.turn) } else { 1.0 };
        if old > 0.0 {
            b.there = old;
            self.paint_field(&mut b, &inks, plate);
            b.there = 1.0;
        }
        if let Some(f) = &self.form {
            self.paint_form(&mut b, f, &inks);
        }
        let k = self.opacity();
        if k < 1.0 {
            fade(b.c, k, rows);
        }
    }

    fn paint_rows(&self, b: &mut Brush, body: &Body, shift: f32, inks: &Inks) {
        let ink = inks.ink;
        let line = self.line();
        if let Some(m) = body.message {
            b.centered(m, 15.0, Weight::Regular, self.left + WIDTH * 0.5, line + body.fixed() * 0.6 + 26.0, WIDTH - 80.0, ink.alpha(inks.note));
        }
        for (i, row) in body.rows.iter().enumerate() {
            let r = body.place(i).shift(self.left, line - shift);
            if r.bottom() < line || r.y > self.plate().bottom() {
                continue;
            }
            if body.lit == Some(i) {
                let held = self.pressed == Some(Spot::Item(i));
                b.fill(r, 18.0, ink.alpha(inks.lit * if held { 1.6 } else { 1.0 }));
            }
            self.paint_icon(b, row, r, inks);
            let (x, mut max) = (self.left + 71.0, WIDTH - 71.0 - 30.0);
            if !row.key.is_empty() {
                // Frame 87 of "Send Email": 40 pixels wide and 31 high, its end where the line above ends.
                let w = (b.text.line(row.key, 11.2, Weight::Medium).width + 10.0).max(22.5);
                let tag = Rect::new(self.left + WIDTH - INSET - w, r.cy() - 8.75, w, 17.5);
                b.fill(tag, 4.6, inks.chip);
                b.centered(row.key, 11.2, Weight::Medium, tag.cx(), tag.cy(), w, ink.alpha(inks.heading));
                max -= w;
            }
            if row.note.is_empty() {
                b.left(&row.name, 16.0, Weight::Medium, x, r.cy(), max, ink.alpha(inks.title));
            } else {
                b.left(&row.name, 16.0, Weight::Medium, x, r.y + 18.2, max, ink.alpha(inks.title));
                b.left(&row.note, 14.0, Weight::Regular, x, r.y + 38.6, max, ink.alpha(inks.note));
            }
        }
    }

    fn paint_icon(&self, b: &mut Brush, row: &Row, r: Rect, inks: &Inks) {
        let (x, y) = (self.left + 35.6, r.cy());
        if let Some(face) = row.face {
            let side = (SMALL_ICON / BODY * b.k).round();
            b.icon(&face.picture(side as i32, false), x, y + 0.3, side / b.k, 0.0);
            let tint = if let Deal::Deed(d) = row.deal { self.tint(d) } else { 0.0 };
            if tint > 0.0 {
                let there = b.there;
                b.there *= tint;
                b.icon(&face.picture(side as i32, true), x, y + 0.3, side / b.k, 0.0);
                b.there = there;
            }
            return;
        }
        match &row.icon {
            // The icons of files are not on a tile.
            Some(i) if row.kind == Kind::File => b.icon(i, x, y, SMALL_ICON + 2.0, 0.0),
            Some(i) => b.icon(i, x, y + 0.3, SMALL_ICON / BODY, 0.0),
            None => {
                b.fill(Rect::new(x - 16.0, y - 16.0, 32.0, 32.0), 7.6, inks.ink.alpha(0.16));
                b.glyph(row.sign, x, y, 0.95, inks.ink.alpha(inks.sign));
            }
        }
    }

    fn paint_kinds(&self, b: &mut Brush, body: &Body, inks: &Inks) {
        let ink = inks.ink;
        if let Some(h) = body.heading {
            b.left(h, 15.0, Weight::SemiBold, self.left + INSET, self.line() + 24.0, 300.0, ink.alpha(inks.heading));
        }
        for (kind, r) in self.chips(body, b.text) {
            let chosen = body.chosen == Some(kind);
            b.fill(r, 8.0, if chosen { ink.alpha(inks.heading) } else { inks.chip });
            if !chosen && self.hover == Some(Spot::Chip(kind)) {
                b.fill(r, 8.0, ink.alpha(0.07));
            }
            let color = if chosen { if ink == Rgba::BLACK { Rgba::WHITE } else { Rgba::BLACK.alpha(0.85) } } else { ink.alpha(inks.heading) };
            b.centered(kind.title(), 14.5, Weight::Regular, r.cx(), r.cy(), r.w, color);
        }
    }

    fn paint_grid(&self, b: &mut Brush, body: &Body, shift: f32, inks: &Inks) {
        let ink = inks.ink;
        let (x0, line) = (self.left, self.line() - shift);
        let end = self.plate().bottom();
        for (i, s) in body.sections.iter().enumerate() {
            let y = line + s.y;
            if y > end || y < self.top - 20.0 {
                continue;
            }
            if i > 0 {
                b.line(x0 + INSET, y, WIDTH - 2.0 * INSET, ink.alpha(inks.line));
            }
            b.left(s.title, 15.0, Weight::SemiBold, x0 + INSET, y + 15.4, 400.0, ink.alpha(inks.heading));
            if let Some(link) = s.link {
                let on = self.hover == Some(Spot::Link(i));
                b.right(link, 12.2, Weight::Regular, x0 + WIDTH - INSET, y + 16.0, ink.alpha(if on { inks.title } else { inks.heading * 0.92 }));
            }
        }
        for (i, cell) in body.cells.iter().enumerate() {
            let (x, y) = (x0 + cell.x, line + cell.y);
            if y - 40.0 > end || y + 60.0 < self.top + HEIGHT {
                continue;
            }
            let Some(app) = self.library.apps.get(cell.app) else { continue };
            if body.lit == Some(i) {
                b.fill(body.place(i).shift(x0, line), 16.0, ink.alpha(inks.lit));
            }
            let held = self.pressed == Some(Spot::Item(i));
            match &app.icon {
                Some(p) => b.icon(p, x, y + 0.5, BIG_ICON / BODY, if held { 0.28 } else { 0.0 }),
                None => {
                    b.fill(Rect::new(x - 30.0, y - 30.0, 60.0, 60.0), 14.0, ink.alpha(0.12));
                    b.glyph(Glyph::Apps, x, y, 1.3, ink.alpha(inks.note));
                }
            }
            b.centered(&app.name, 12.8, Weight::Medium, x, y + 48.6, 114.0, ink.alpha(inks.label));
        }
    }

    /// How wide a part of the text in the field is.
    fn wide(part: &str, text: &mut Text) -> f32 {
        text.line(part, TEXT, Weight::Regular).width
    }

    /// The place in the text that is nearest to a column of the screen.
    fn letter_at(&self, x: f32, text: &mut Text) -> usize {
        let place = self.form.as_ref().and_then(|f| Some((Form::inside(f.place(f.at)?).0, f.blank().pushed.get())));
        let (from, pushed) = place.unwrap_or((TEXT_AT, self.pushed.get()));
        let x = x - self.left - from + pushed;
        let s = self.line_of_text().text();
        let ends = s.char_indices().map(|c| c.0).chain([s.len()]);
        ends.map(|i| (i, (Self::wide(&s[..i], text) - x).abs())).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |b| b.0)
    }

    fn paint_field(&self, b: &mut Brush, inks: &Inks, plate: Rect) {
        let ink = inks.ink;
        let (x0, y) = (self.left, self.top + RADIUS);
        if self.view == View::All { b.glyph(Glyph::Search, x0 + 31.6, y, 1.5, ink.alpha(inks.sign)) } else { b.sign_of(self.view, x0 + 31.6, y, ink.alpha(inks.sign)) }
        let open = ((self.below() - self.extra()) / 6.0).clamp(0.0, 1.0);
        if open > 0.0 {
            let w = (plate.w - INSET - 1.0).min(WIDTH - 2.0 * INSET);
            b.line(x0 + INSET, self.line(), w, ink.alpha(inks.line * open));
        }
        // The buttons lose their signs before they lose their shape.
        let left = 1.0 - (self.width.value / 0.3).clamp(0.0, 1.0);
        for (i, r) in self.buttons().filter(|_| left > 0.0) {
            let view = self.buttons[i];
            if self.hover == Some(Spot::Button(view)) {
                b.fill(r, r.w * 0.5, ink.alpha(0.05 * left));
            }
            b.sign_of(view, r.cx(), r.cy(), ink.alpha(inks.sign * left));
        }
        let mut room = plate.w - TEXT_AT - 26.0;
        if self.sort_button().is_some() && self.width.value > 0.9 {
            let on = if self.hover == Some(Spot::Sort) { 1.25 } else { 1.0 };
            let (x, color) = (x0 + WIDTH - 35.0, ink.alpha((inks.sign * on).min(1.0)));
            if self.by_name { b.centered(t("А–Я", "A–Z"), 14.5, Weight::SemiBold, x, y, 60.0, color) } else { b.glyph(Glyph::Grid, x, y, 0.98, color) }
            room -= 34.0;
        }
        let text_at = x0 + TEXT_AT;
        let s = self.field.text();
        if s.is_empty() {
            let pointed = self.hover.and_then(|h| if let Spot::Button(v) = h { Some(v) } else { None }).filter(|_| left > 0.5);
            b.left(pointed.unwrap_or(self.view).title(), TEXT, Weight::Regular, text_at, y, room, ink.alpha(inks.hint));
            if let Some(view) = pointed {
                let end = plate.right() - 20.0;
                for (label, x, w) in [("Ctrl", end - 52.0, 30.0), (view.number(), end - 18.0, 18.0)] {
                    b.fill(Rect::new(x, y - 9.0, w, 18.0), 5.0, ink.alpha(0.055));
                    b.centered(label, 11.5, Weight::Medium, x + w * 0.5, y, w, ink.alpha(inks.sign));
                }
            }
            self.pushed.set(0.0);
        } else {
            self.paint_text(b, s, text_at, y, room, inks);
        }
        if self.form.is_none() && self.caret_is_on() {
            let x = text_at + Self::wide(&s[..self.field.caret()], b.text) - self.pushed.get();
            b.fill(Rect::new(x - 1.2, y - 15.5, 2.0, 31.0), 1.0, Rgba::hex(ACCENT));
        }
    }

    fn paint_text(&self, b: &mut Brush, s: &str, x: f32, y: f32, room: f32, inks: &Inks) {
        let ink = inks.ink;
        let (whole, caret) = (Self::wide(s, b.text), Self::wide(&s[..self.field.caret()], b.text));
        let pushed = self.pushed.get().clamp(caret - room, caret).min((whole - room).max(0.0)).max(0.0);
        self.pushed.set(pushed);
        let (from, to) = self.field.selection();
        if from != to {
            let (a, z) = (Self::wide(&s[..from], b.text), Self::wide(&s[..to], b.text));
            let (a, z) = ((a - pushed).max(-2.0), (z - pushed).min(room));
            b.fill(Rect::new(x + a, y - 15.5, z - a, 31.0), 4.0, Rgba::hex(ACCENT).alpha(0.30));
        }
        // Only whole letters are shown: what is pushed out to the left is left out.
        let first = s.char_indices().map(|c| c.0).find(|i| Self::wide(&s[..*i], b.text) >= pushed - 0.5).unwrap_or(0);
        let start = Self::wide(&s[..first], b.text);
        b.left(&s[first..], TEXT, Weight::Regular, x + start - pushed, y, room - (start - pushed), ink.alpha(inks.title));
        let Some((name, goes_on)) = self.completion().filter(|_| self.field.at_end() && pushed == 0.0) else { return };
        let end = x + whole;
        let left = room - whole;
        if left < 70.0 {
            return;
        }
        let small = ink.alpha(inks.note);
        let deed = self.body.lit.and_then(|l| self.body.rows.get(l)).and_then(|r| if let Deal::Deed(d) = r.deal { Some((d, r.fit == MEANT)) } else { None });
        if let Some((d, true)) = deed
            && self.paint_preview(b, d, end, x + room, inks)
        {
            return;
        }
        if goes_on {
            let skip = s.chars().count();
            let rest: String = name.chars().skip(skip).collect();
            let word = if deed.is_some() { t("Выполнить", "Run") } else { t("Открыть", "Open") };
            let (rest_wide, word_wide) = (Self::wide(&rest, b.text), b.text.line(word, 15.0, Weight::Regular).width);
            if rest_wide + word_wide + 54.0 > left {
                return;
            }
            b.fill(Rect::new(end + 1.5, y - 16.0, rest_wide + word_wide + 50.0, 32.0), 9.0, Rgba::hex(ACCENT).alpha(0.26));
            b.left(&rest, TEXT, Weight::Regular, end, y, left, ink.alpha(inks.title));
            b.left("—", 15.0, Weight::Regular, end + rest_wide + 11.0, y + 1.5, 30.0, small);
            b.left(word, 15.0, Weight::Regular, end + rest_wide + 36.0, y + 1.5, 100.0, small);
        } else {
            let sum = self.body.rows.first().is_some_and(|r| r.kind == Kind::Sum && self.body.lit == Some(0));
            let tail = if sum { format!("= {name}") } else { format!("— {name}") };
            b.left(&tail, TEXT, Weight::Regular, end + 11.0, y, left - 11.0, ink.alpha(inks.hint));
        }
    }
}

impl Spotlight {
    /// The sentence of an action behind its two letters, as long as it fits (frame 70 of "Quick Keys").
    fn paint_preview(&self, b: &mut Brush, deed: Deed, end: f32, last: f32, inks: &Inks) -> bool {
        let Some(mut f) = Form::new(deed) else { return false };
        f.arrange(None, b.text);
        let (from, y) = (end + 36.0 - TEXT_AT, self.top);
        if f.lines > 1 || f.laid.last().is_none_or(|l| from + l.rect.right() > last) {
            return false;
        }
        let color = inks.ink.alpha(inks.hint);
        b.fill(Rect::new(end + 13.0, y + RADIUS + 0.4, 12.4, 1.8), 0.0, color);
        for l in &f.laid {
            let r = l.rect.shift(from, y);
            match l.piece {
                Piece::Word(w) => b.left(w, TEXT, Weight::Regular, r.x, r.cy(), r.w + 1.0, color),
                Piece::Blank(i) => {
                    let (blank, (x, w)) = (&f.blanks[i], Form::inside(r));
                    b.fill(r, form::ROUND, inks.faint);
                    b.left(if blank.field.is_empty() { blank.hint } else { blank.field.text() }, TEXT, Weight::Regular, x, r.cy(), w + 1.0, color);
                }
            }
        }
        true
    }

    fn paint_form(&self, b: &mut Brush, f: &Form, inks: &Inks) {
        let ink = inks.ink;
        // Its icon is a little smaller than in a row, 49 pixels instead of 57.
        b.there = between(ICON_COMES, self.turn);
        let side = (SMALL_ICON / BODY * b.k).round();
        let on = !matches!(f.deed.task(&self.told), Some(Task::Sound(true)));
        b.icon(&Face::Deed(f.deed, on).picture(side as i32, false), self.left + 33.5, self.top + RADIUS + 0.2, 27.6 / BODY, 0.0);
        b.there = between(WORDS_COME, self.turn);
        if b.there <= 0.0 {
            b.there = 1.0;
            return;
        }
        for l in &f.laid {
            let r = l.rect.shift(self.left, self.top);
            match l.piece {
                Piece::Word(w) => b.left(w, TEXT, Weight::Regular, r.x, r.cy(), r.w + 1.0, ink.alpha(inks.title)),
                Piece::Blank(i) => self.paint_blank(b, f, i, r, inks),
            }
        }
        let open = ((self.below() - self.extra()) / 6.0).clamp(0.0, 1.0);
        if open > 0.0 {
            b.line(self.left + INSET, self.line(), WIDTH - 2.0 * INSET, ink.alpha(inks.line * open));
        }
        let known = self.known();
        if let Some((r, words)) = f.said.filter(|_| self.ended).zip(f.outcome(&known)) {
            let (r, end) = (r.shift(self.left, self.top + 3.4), self.left + r.x - form::SAID);
            let color = ink.alpha(if self.hover == Some(Spot::Said) { inks.title } else { inks.note });
            b.fill(Rect::new(end + form::DASH, r.cy() - 0.4, 12.0, 1.3), 0.0, color);
            b.left(&words, form::SMALL, Weight::Regular, r.x, r.cy(), r.w + 1.0, color);
        }
        b.there = 1.0;
    }

    fn paint_blank(&self, b: &mut Brush, f: &Form, i: usize, r: Rect, inks: &Inks) {
        let (blank, now, ink) = (&f.blanks[i], f.at == i, inks.ink);
        b.fill(r, form::ROUND, inks.blank);
        if !now && self.hover == Some(Spot::Blank(i)) {
            b.fill(r, form::ROUND, ink.alpha(0.04));
        }
        let (x, room) = Form::inside(r);
        let field = &blank.field;
        let (s, y) = (field.text(), r.cy());
        if s.is_empty() {
            let color = if now { ink.alpha(inks.hint) } else { inks.link };
            b.left(blank.hint, TEXT, Weight::Regular, x, y, room + 1.0, color);
            blank.pushed.set(0.0);
        } else {
            let wide = |part: &str, b: &mut Brush| Self::wide(part, b.text);
            let (whole, caret) = (wide(s, b), if now { wide(&s[..field.caret()], b) } else { 0.0 });
            let pushed = blank.pushed.get().clamp(caret - room, caret).min((whole - room).max(0.0)).max(0.0);
            blank.pushed.set(pushed);
            let (from, to) = field.selection();
            if now && from != to {
                let (a, z) = ((wide(&s[..from], b) - pushed).max(-2.0), (wide(&s[..to], b) - pushed).min(room));
                b.fill(Rect::new(x + a, y - 14.5, z - a, 29.0), 4.0, Rgba::hex(ACCENT).alpha(0.26));
            }
            let first = s.char_indices().map(|c| c.0).find(|i| wide(&s[..*i], b) >= pushed - 0.5).unwrap_or(0);
            let start = wide(&s[..first], b);
            b.left(&s[first..], TEXT, Weight::Regular, x + start - pushed, y, room - (start - pushed) + 1.0, if now { ink.alpha(inks.title) } else { inks.link });
        }
        if now && self.caret_is_on() {
            let at = x + Self::wide(&s[..field.caret()], b.text) - blank.pushed.get();
            b.fill(Rect::new(at - 1.4, y - 15.2, 2.0, 30.4), 1.0, Rgba::hex(ACCENT));
        }
    }
}

/// As `Canvas::fade`, for the first rows only.
fn fade(c: &mut Canvas, k: f32, rows: i32) {
    let k = (k.clamp(0.0, 1.0) * 256.0) as u32;
    let end = (rows * c.w) as usize;
    for p in &mut c.px[..end] {
        *p = p.map(|v| ((v as u32 * k) >> 8) as u8);
    }
}

/// Draws in points of the screen; `there` makes everything that it draws fainter.
struct Brush<'a> {
    c: &'a mut Canvas,
    text: &'a mut Text,
    k: f32,
    origin: (f32, f32),
    there: f32,
}

impl Brush<'_> {
    fn px(&self, r: Rect) -> Rect {
        r.shift(-self.origin.0, -self.origin.1).scale(self.k)
    }

    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.origin.0) * self.k, (y - self.origin.1) * self.k)
    }

    /// As `Canvas::fill`, but quicker for something as wide as a row: only its ends need a closer look.
    fn fill(&mut self, r: Rect, radius: f32, color: Rgba) {
        let (area, color) = (self.px(r), color.alpha(self.there));
        if area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        let shape = Shape::new(area, radius * self.k);
        let (x0, y0, x1, y1) = self.c.span(area.grow(1.0));
        let (s0, s1) = shape.straight(0.0, x0, x1);
        // Long, neutral highlights use the same blend on every interior
        // pixel. Tabulate the exact rounding once per channel value.
        let alpha = color.3 * 255.0;
        let table = (s1 - s0 >= 96 && y1 - y0 >= 8 && color.0 == color.1 && color.1 == color.2).then(|| {
            let k = 1.0 - alpha / 255.0;
            let tint = color.0 * alpha;
            let rgb: [u8; 256] = std::array::from_fn(|i| (tint + i as f32 * k + 0.5) as u8);
            let coverage: [u8; 256] = std::array::from_fn(|i| (alpha + i as f32 * k + 0.5) as u8);
            (rgb, coverage)
        });
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let at = |x: f32| (0.5 - shape.at(x, py).0).clamp(0.0, 1.0) * color.3 * 255.0;
            let middle = at(area.cx());
            let row = self.c.row(y);
            for x in (x0..s0).chain(s1..x1) {
                let a = at(x as f32 + 0.5);
                over(&mut row[x as usize], color.2 * a, color.1 * a, color.0 * a, a);
            }
            let pixels = &mut row[s0 as usize..s1 as usize];
            if let Some((rgb, coverage)) = &table && middle == alpha {
                for p in pixels {
                    *p = [rgb[p[0] as usize], rgb[p[1] as usize], rgb[p[2] as usize], coverage[p[3] as usize]];
                }
            } else {
                for p in pixels {
                    over(p, color.2 * middle, color.1 * middle, color.0 * middle, middle);
                }
            }
        }
    }

    /// A thin line on whole pixels.
    fn line(&mut self, x: f32, y: f32, w: f32, color: Rgba) {
        let area = self.px(Rect::new(x, y, w, 0.0));
        self.c.fill(Rect::new(area.x, area.y.round(), area.w, self.k.floor().max(1.0)), 0.0, color.alpha(self.there));
    }

    fn glyph(&mut self, g: Glyph, x: f32, y: f32, size: f32, color: Rgba) {
        let (x, y) = self.at(x, y);
        g.draw(self.c, x, y, self.k * size, color.alpha(self.there));
    }

    /// The sign of a view on its button.
    fn sign_of(&mut self, view: View, x: f32, y: f32, color: Rgba) {
        match view {
            View::All => self.glyph(Glyph::Search, x, y, 1.0, color),
            View::Apps => self.glyph(Glyph::Apps, x, y, 1.0, color),
            View::Files => self.glyph(Glyph::Folder, x, y, 1.0, color),
            View::Actions => {
                let at = self.at(x, y);
                draw_thin(self.c, FLASH, at.0, at.1, self.k * 1.08, color.alpha(self.there));
            }
            View::Clips => {
                let at = self.at(x, y);
                Sign::Copy.draw(self.c, at.0, at.1, self.k * 1.36, color.alpha(self.there));
            }
        }
    }

    /// A square picture around a point.
    fn icon(&mut self, picture: &Bitmap, x: f32, y: f32, side: f32, shade: f32) {
        let area = self.px(Rect::new(x - side * 0.5, y - side * 0.5, side, side));
        self.c.image(area, picture, self.there, shade);
    }

    #[allow(clippy::too_many_arguments)]
    fn left(&mut self, s: &str, size: f32, w: Weight, x: f32, y: f32, max: f32, color: Rgba) {
        let line = self.text.line_within(s, size * self.k, w, max * self.k);
        let (x, y) = self.at(x, y);
        self.text.draw_centered(self.c, &line, x, y, color.alpha(self.there));
    }

    #[allow(clippy::too_many_arguments)]
    fn centered(&mut self, s: &str, size: f32, w: Weight, x: f32, y: f32, max: f32, color: Rgba) {
        let line = self.text.line_within(s, size * self.k, w, max * self.k);
        let (x, y) = self.at(x, y);
        self.text.draw_centered(self.c, &line, x - line.width * 0.5, y, color.alpha(self.there));
    }

    fn right(&mut self, s: &str, size: f32, w: Weight, x: f32, y: f32, color: Rgba) {
        let line = self.text.line(s, size * self.k, w);
        let (x, y) = self.at(x, y);
        self.text.draw_centered(self.c, &line, x - line.width, y, color.alpha(self.there));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1440.0, 900.0);
    /// Width of the field with the three buttons that are always there.
    const SHORT: f32 = WIDTH - 3.0 * (HEIGHT + GAP);

    fn library() -> Arc<Library> {
        let app = |(name, group, used): (&str, Group, f32)| App { id: format!("c:\\{name}.exe"), target: name.into(), name: name.into(), icon: None, group, used, key: Name::new(name) };
        let mut names = vec![("Notepad", Group::Work, 1.0), ("Браузер", Group::Internet, 3.0), ("Заметки", Group::Work, 2.0), ("Keynote", Group::Work, 0.0), ("Привет", Group::Other, 0.0)];
        names.extend(["Игра 1", "Игра 2", "Игра 3", "Игра 4", "Игра 5", "Игра 6", "Игра 7"].map(|n| (n, Group::Games, 0.0)));
        let page = |name: &'static str| Page { uri: "ms-settings:sound", name, keys: vec![Name::new(name)] };
        Arc::new(Library { apps: names.into_iter().map(app).collect(), pages: vec![page("Звук"), page("Экран")], ..Library::default() })
    }

    fn file(name: &str) -> File {
        File { path: format!("c:\\{name}"), name: name.into(), note: "Документы".into(), folder: false, icon: None, key: Name::new(name) }
    }

    fn new(view: View) -> Spotlight {
        let mut s = Spotlight::new(view, library(), SCREEN, SCREEN.1 - 80.0, 0);
        run(&mut s, 1.5);
        s
    }

    fn run(s: &mut Spotlight, seconds: f32) {
        (0..(seconds * 1000.0).round() as usize).for_each(|_| {
            s.step(0.001);
        });
    }

    fn names(s: &Spotlight) -> Vec<&str> {
        s.body.rows.iter().map(|r| r.name.as_str()).collect()
    }

    fn press(s: &mut Spotlight, key: Key) -> Vec<Act> {
        s.key(key, Held::default());
        s.acts()
    }

    fn click(s: &mut Spotlight, x: f32, y: f32) -> Vec<Act> {
        let mut text = Text::new();
        s.press(x, y, false, &mut text);
        s.release(x, y, Held::default(), &mut text);
        s.acts()
    }

    /// Moves the pointer over the field so that the buttons come out.
    fn wave(s: &mut Spotlight) {
        let mut text = Text::new();
        for i in 0..2 {
            s.point(s.left + 200.0 + 5.0 * i as f32, s.top + 20.0, false, &mut text);
        }
        run(s, 1.5);
    }

    /// How far some edge has gone from `from` to `to`, against what was seen in the frames.
    fn follows(s: &mut Spotlight, seen: &[(f32, f32)], (from, to): (f32, f32), off: f32, edge: impl Fn(&Spotlight) -> f32) {
        let mut now = 0.0;
        for &(at, part) in seen {
            run(s, at - now);
            now = at;
            let gone = (edge(s) - from) / (to - from);
            assert!((gone - part).abs() < off, "at {at}: {gone}, seen {part}");
        }
    }

    #[test]
    fn everything_is_where_it_is_on_the_mac() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1.2, "{a} {b}");
        // Edges of frame 52 of the recording with the programs, in pixels; the panel is 823 of them wide.
        let pt = |px: f32| px * WIDTH / 823.0;
        let mut s = new(View::All);
        wave(&mut s);
        near(s.plate().h, pt(202.0 - 129.0));
        s.equip(true, Some(Arc::default()), State::default());
        wave(&mut s);
        near(s.plate().w, pt(1031.5 - 548.5));
        near(s.button(3).right(), s.left + WIDTH);
        near(s.button(0).x - s.plate().right(), pt(1045.0 - 1031.5));
        near(s.button(1).cx() - s.button(0).cx(), pt(1165.5 - 1081.0));
        // And of frame 253.
        let mut s = new(View::Apps);
        near(s.plate().h, pt(953.0 - 129.0));
        near(s.top + s.tall * 0.5, SCREEN.1 * 0.5);
        let (a, b) = (&s.body.cells[0], &s.body.cells[1]);
        near(a.x, pt(651.5 - 548.5));
        near(a.y + HEIGHT, pt(318.5 - 129.0));
        near(b.x - a.x, pt(154.3));
        near(s.body.sections[1].y + HEIGHT, pt(426.0 - 129.0));
        near(s.body.sections[2].y - s.body.sections[1].y, pt(635.5 - 426.0));
        // Frame 70 of the one with quick commands: the same panel is 1136 pixels wide there.
        let pt = |px: f32| px * WIDTH / 1136.0;
        s = new(View::All);
        s.insert("о");
        s.take(s.asked, (0..5).map(|i| file(&format!("Отчет {i}"))).collect());
        s.body.chips = vec![Kind::App, Kind::File];
        near(s.body.place(0).y + HEIGHT, pt(326.0 - 147.0));
        near(s.body.place(0).h, pt(99.6));
        near(s.body.place(4).bottom() + 8.0 + HEIGHT, pt(837.0 - 147.0));
        near(s.body.place(0).x, pt(409.0 - 392.0));
    }

    #[test]
    fn the_shapes_become_one_panel_as_on_the_mac() {
        // The lower and the right edge in frames 77 to 111; they set off a little after frame 75.
        let at = |frame: i32| (frame as f32 - 75.2) / 60.0;
        let down = [(77, 0.158), (79, 0.345), (81, 0.656), (83, 0.863), (85, 0.965), (87, 1.005), (89, 1.011), (93, 1.008), (97, 1.0), (103, 0.997), (111, 1.0)];
        let right = [(77, 0.206), (79, 0.465), (81, 0.785), (83, 0.941), (85, 1.0), (87, 1.018), (89, 1.021), (93, 1.015), (97, 1.0), (103, 0.991), (111, 0.997)];
        let mut s = new(View::All);
        wave(&mut s);
        let mut other = Spotlight::new(View::All, library(), SCREEN, SCREEN.1 - 80.0, 0);
        wave(&mut other);
        s.set_view(View::Apps);
        other.set_view(View::Apps);
        let (top, left, tall) = (s.top, s.left, s.tall);
        follows(&mut s, &down.map(|(f, p)| (at(f), p)), (top + HEIGHT, top + tall), 0.045, |s| s.plate().bottom());
        follows(&mut other, &right.map(|(f, p)| (at(f), p)), (left + SHORT, left + WIDTH), 0.045, |s| s.plate().right());
    }

    #[test]
    fn the_buttons_run_together_as_on_the_mac() {
        // Frame 77: the edge had gone 0.206 of its way, two buttons were 70 pixels apart instead of 84.7 and 61 wide
        // instead of 72.6. Frame 79: 0.465, 51 of them from the third to the fourth button.
        let mut s = new(View::All);
        for (gone, apart, wide) in [(0.0, 1.0, 1.0), (0.206, 0.826, 0.84), (0.465, 0.67, 0.83)] {
            s.width = Spring::at(gone);
            let near = (s.button(1).cx() - s.button(0).cx()) / (HEIGHT + GAP);
            assert!((near - apart).abs() < 0.03, "{near} {apart}");
            assert!((s.button(1).w / HEIGHT - wide).abs() < 0.03, "{}", s.button(1).w / HEIGHT);
        }
        // Before the edge has arrived there is nothing left of them, as in frame 81.
        s.width = Spring::at(0.785);
        assert_eq!(s.buttons().count(), 0);
    }

    #[test]
    fn results_unroll_and_roll_up_as_on_the_mac() {
        // Three recordings: "sm" and "ar" with five results, "Send" with six. Every one began between two frames.
        let opened: [(f32, &[(i32, f32)]); 3] = [
            (47.8, &[(48, 0.022), (50, 0.335), (52, 0.721), (54, 0.907), (56, 0.995), (58, 1.032), (60, 1.037), (62, 1.027), (64, 1.014), (68, 1.002)]),
            (302.6, &[(304, 0.142), (306, 0.587), (308, 0.844), (310, 0.968), (312, 1.022), (314, 1.037), (316, 1.032), (318, 1.019), (322, 1.003)]),
            (63.0, &[(63, 0.023), (65, 0.307), (67, 0.685), (69, 0.877), (71, 0.975), (73, 1.020), (75, 1.033), (77, 1.029), (79, 1.016), (83, 1.003)]),
        ];
        let closed: [(f32, &[(i32, f32)]); 3] = [
            (148.8, &[(150, 0.054), (152, 0.271), (154, 0.543), (156, 0.768), (158, 0.919), (160, 1.003), (162, 1.036), (164, 1.036), (166, 1.024), (168, 1.003), (172, 0.998)]),
            (346.3, &[(348, 0.093), (350, 0.337), (352, 0.604), (354, 0.810), (356, 0.944), (358, 1.015), (360, 1.036), (362, 1.034), (364, 1.015), (368, 1.0)]),
            (174.9, &[(177, 0.146), (179, 0.386), (181, 0.632), (183, 0.818), (185, 0.935), (187, 0.997), (189, 1.014), (193, 1.006), (197, 0.999)]),
        ];
        let seen = |(start, frames): (f32, &[(i32, f32)])| frames.iter().map(|(f, p)| ((*f as f32 - start) / 60.0, *p)).collect::<Vec<_>>();
        for i in 0..3 {
            let mut s = new(View::All);
            s.insert("о");
            s.take(s.asked, (0..5 + (i == 2) as usize).map(|i| file(&format!("Отчет {i}"))).collect());
            let (field, open) = (s.top + HEIGHT, s.top + HEIGHT + s.goal());
            follows(&mut s, &seen(opened[i]), (field, open), 0.03, |s| s.plate().bottom());
            run(&mut s, 1.0);
            press(&mut s, Key::Escape);
            follows(&mut s, &seen(closed[i]), (open, field), 0.03, |s| s.plate().bottom());
        }
    }

    #[test]
    fn the_glass_has_the_colours_and_the_shadow_of_the_mac() {
        // What was behind the glass, blurred as much as the glass does it, and what it looked like there, as RGB.
        let seen = [([195, 195, 191], [235, 239, 238]), ([136, 178, 186], [201, 237, 245]), ([89, 170, 225], [173, 238, 253]), ([6, 88, 195], [152, 214, 251]), ([45, 116, 205], [165, 217, 250]), ([178, 191, 191], [224, 236, 239]), ([8, 76, 182], [158, 208, 248])];
        let mut text = Text::new();
        let mut s = new(View::Apps);
        s.library = Arc::default();
        s.refresh(false);
        run(&mut s, 2.0);
        s.height = Spring::at((s.tall - HEIGHT) / WIDTH);
        let win = s.window();
        let (w, h) = (win.w.ceil() as i32, win.h.ceil() as i32);
        let mut c = Canvas::new(w, h);
        let at = |c: &Canvas, x: f32, y: f32| c.px[((y - win.y) as i32 * w + (x - win.x) as i32) as usize];
        for (behind, front) in seen {
            let [r, g, b] = behind;
            let panes = Panes::new(&Backdrop::flat([b, g, r]), false, w, h);
            s.paint(&mut c, &mut text, &panes, 1.0);
            let p = at(&c, s.left + 300.0, s.top + 400.0);
            let off = (0..3).map(|i| p[2 - i].abs_diff(front[i])).max();
            assert!(off <= Some(9), "over {behind:?}: {p:?}, seen {front:?}");
        }
        // How dark the shadow was so many points below the panel, and next to it.
        let plate = s.plate();
        for (d, part) in [(2.0, 0.22), (8.0, 0.20), (16.0, 0.16), (26.0, 0.125), (32.0, 0.095), (40.0, 0.06), (50.0, 0.03)] {
            let a = at(&c, plate.cx(), plate.bottom() + d)[3] as f32 / 255.0;
            assert!((a - part).abs() < 0.03, "{d} below: {a}, seen {part}");
        }
        for (d, part) in [(2.0, 0.115), (8.0, 0.09), (16.0, 0.055), (26.0, 0.028)] {
            let a = at(&c, plate.right() + d, plate.cy())[3] as f32 / 255.0;
            assert!((a - part).abs() < 0.02, "{d} next to it: {a}, seen {part}");
        }
    }

    #[test]
    fn it_never_reaches_beyond_its_window() {
        for (screen, floor) in [(SCREEN, 820.0), ((1280.0, 720.0), 640.0), ((2560.0, 1440.0), 1360.0), ((800.0, 480.0), 400.0)] {
            let mut s = Spotlight::new(View::All, library(), screen, floor, 0);
            let win = s.window();
            assert!(s.top >= BAR && s.top + s.tall <= floor, "{screen:?}");
            wave(&mut s);
            s.set_view(View::Apps);
            for _ in 0..600 {
                s.step(0.002);
                assert!(s.plate().bottom() + 65.0 <= win.bottom() + 1.0 && s.plate().right() + 34.0 <= win.right());
                assert_eq!(s.window(), win, "it stays the same while it is open");
            }
        }
    }

    #[test]
    fn at_rest_it_needs_no_new_picture() {
        for view in [View::All, View::Apps, View::Files] {
            let mut s = new(view);
            // Only the caret goes on and off, about twice a second.
            let drawn = (0..1440).filter(|_| s.step(1.0 / 144.0)).count();
            assert!(drawn <= 20, "{view:?}: {drawn}");
        }
        assert!(new(View::All).rows(2.0) < new(View::Apps).rows(2.0) / 3);
    }

    #[test]
    fn waiting_for_messages_keeps_the_caret_in_time_and_new_animation_starts_normally() {
        let mut s = new(View::All);
        s.idle = 0.0;
        assert!(s.caret_is_on());
        s.waited(BLINK - 0.02);
        assert!(!s.step(0.001));
        s.waited(0.03);
        assert!(s.step(0.001) && !s.caret_is_on());
        assert!(!s.step(0.001));
        s.waited(BLINK);
        assert!(s.step(0.001) && s.caret_is_on());
        s.waited(8.0);
        let mut fresh = new(View::All);
        for search in [&mut fresh, &mut s] {
            search.insert("notepad");
            assert!(search.step(0.007));
        }
        assert_eq!(s.plate(), fresh.plate(), "no jump after the wait");
    }

    #[test]
    fn updating_only_the_search_field_matches_full_frames_and_stops_on_input() {
        let mut text = Text::new();
        for (k, dark, view) in [(1.0, false, View::Apps), (1.25, true, View::All), (1.5, false, View::All), (2.0, true, View::Apps)] {
            let mut s = new(view);
            if view == View::All { s.insert("при"); }
            run(&mut s, 1.0);
            let win = s.window();
            let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            let panes = Panes::new(&Backdrop::flat([90, 180, 122]), dark, w, h);
            let (mut original, mut next) = (Canvas::new(w, h), Canvas::new(w, h));
            s.paint(&mut next, &mut text, &panes, k);
            for _ in 0..3 {
                s.waited(BLINK);
                assert!(s.step(0.001));
                let rows = s.paint_update(&mut next, &mut text, &panes, k);
                assert!(rows > 0 && rows < h / 4, "{view:?} at {k} draws {rows} rows out of {h}");
                assert_eq!(next.h, h);
                s.paint(&mut original, &mut text, &panes, k);
                assert!(original.px == next.px, "only the field can change at {k}");
            }
            s.waited(BLINK);
            s.insert("в");
            assert!(s.step(0.001));
            assert_eq!(s.paint_update(&mut next, &mut text, &panes, k), h);
            s.paint(&mut original, &mut text, &panes, k);
            assert!(original.px == next.px, "a keystroke must refresh the results");
        }
    }

    #[test]
    fn large_neutral_highlights_blend_like_the_individual_pixels() {
        let mut text = Text::new();
        let (w, h) = (540, 138);
        let mut from = Canvas::new(w, h);
        for (i, p) in from.px.iter_mut().enumerate() {
            *p = [i as u8, (i / 3) as u8, (i / 5) as u8, (i / 7) as u8];
        }
        let r = Rect::new(-1.25, 4.5, 508.0, 98.25);
        for (c, a) in [(0.0, 0.1), (0.0, 0.16), (0.3, 0.27), (1.0, 0.13), (1.0, 0.42), (1.0, 1.0)] {
            let ink = Rgba(c, c, c, a);
            let (mut slow, mut fast) = (Canvas::new(w, h), Canvas::new(w, h));
            slow.px.copy_from_slice(&from.px);
            fast.px.copy_from_slice(&from.px);
            slow.fill(r, 18.0, ink);
            let mut brush = Brush { c: &mut fast, text: &mut text, k: 1.0, origin: (0.0, 0.0), there: 1.0 };
            brush.fill(r, 18.0, ink);
            assert!(slow.px == fast.px, "neutral {c} at {a}");
        }
    }

    #[test]
    fn the_buttons_only_come_out_for_the_pointer() {
        let mut s = new(View::All);
        assert_eq!((s.plate().w, s.buttons().count()), (WIDTH, 0));
        wave(&mut s);
        assert_eq!((s.plate().w, s.buttons().count()), (SHORT, 3));
        s.insert("а");
        run(&mut s, 1.0);
        assert_eq!((s.plate().w, s.buttons().count()), (WIDTH, 0));
        press(&mut s, Key::Escape);
        run(&mut s, 1.0);
        assert_eq!(s.plate().w, WIDTH, "the pointer has not moved since");
        wave(&mut s);
        let r = s.button(0);
        assert!(s.inside(r.cx(), r.cy()) && !s.inside(r.x - GAP * 0.5, r.cy()));
        click(&mut s, r.cx(), r.cy());
        assert_eq!(s.view, View::Apps);
    }

    #[test]
    fn the_best_one_is_first_and_the_rest_is_sorted_by_kind() {
        let mut s = new(View::All);
        s.deeds.clear();
        s.insert("note");
        assert_eq!(s.acts(), [Act::Find(1, "note".into())]);
        s.take(1, vec![file("note.txt"), file("Keynote.pdf"), file("Банкнота.txt")]);
        // A program that begins with it, then the other programs, then files; what does not fit is left out.
        assert_eq!(names(&s), ["Notepad", "Keynote", "note.txt", "Keynote.pdf"]);
        assert_eq!(s.body.chips, [Kind::App, Kind::File]);
        assert_eq!(press(&mut s, Key::Enter), [Act::App { id: "c:\\Notepad.exe".into(), target: "Notepad".into() }, Act::Close]);
        // The beginning of the name of a file is still better than the middle of the name of a program.
        s.field.set("");
        s.insert("ynote");
        s.take(s.asked, vec![file("ynote.txt")]);
        assert_eq!(names(&s), ["ynote.txt", "Keynote"]);
        s.acts();
        press(&mut s, Key::Down);
        s.key(Key::Enter, Held { ctrl: true, shift: false });
        assert_eq!(s.acts(), [Act::Reveal("c:\\Keynote.exe".into()), Act::Close]);
    }

    #[test]
    fn what_was_chosen_stays_chosen_when_something_new_comes() {
        let mut s = new(View::Files);
        s.insert("отчет");
        s.take(s.asked, vec![file("Отчет б"), file("Отчет в"), file("Отчет г")]);
        press(&mut s, Key::Down);
        // The second answer to the same question has more of them, and one belongs before all others.
        s.take(s.asked, vec![file("Отчет"), file("Отчет а"), file("Отчет б"), file("Отчет в"), file("Отчет г")]);
        assert_eq!(names(&s), ["Отчет", "Отчет а", "Отчет б", "Отчет в", "Отчет г"]);
        assert_eq!(press(&mut s, Key::Enter), [Act::File("c:\\Отчет в".into()), Act::Close]);
        // Only the first one, which nobody has chosen, gives way to a better one.
        let mut s = new(View::Files);
        s.insert("отчет");
        s.take(s.asked, vec![file("Отчет б")]);
        s.take(s.asked, vec![file("Отчет"), file("Отчет б")]);
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [Act::File("c:\\Отчет".into()), Act::Close]);
    }

    #[test]
    fn what_is_copied_meanwhile_does_not_take_the_place_of_what_is_pasted() {
        let clips = |all: &[u64]| Arc::new(all.iter().map(|id| Clip { id: *id, text: format!("текст {id}"), note: String::new(), files: false }).collect::<Vec<_>>());
        let mut s = new(View::All);
        s.equip(true, Some(clips(&[2, 1])), State::default());
        s.set_view(View::Clips);
        s.set_clips(clips(&[3, 2, 1]));
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [Act::Clip(2), Act::Close]);
        // The same for the mouse, between the press and the release.
        run(&mut s, 1.0);
        let mut text = Text::new();
        let r = s.body.place(0).shift(s.left, s.line());
        s.press(r.cx(), r.cy(), false, &mut text);
        s.set_clips(clips(&[4, 3, 2, 1]));
        s.release(r.cx(), r.cy(), Held::default(), &mut text);
        assert_eq!(s.acts(), []);
        assert_eq!(click(&mut s, r.cx(), r.cy()), [Act::Clip(4), Act::Close]);
    }

    #[test]
    fn a_program_under_the_pointer_stays_the_one_that_opens() {
        let mut s = new(View::Apps);
        let name = |s: &Spotlight, i: usize| s.library.apps[s.body.cells[i].app].name.clone();
        assert_eq!((name(&s, 0), name(&s, 1)), ("Браузер".into(), "Заметки".into()));
        s.body.lit = Some(0);
        // It was looked at the start menu again: now the notes are used most, and a program is gone.
        let mut l = (*s.library).clone();
        l.apps.remove(0);
        l.apps.iter_mut().filter(|a| a.name == "Заметки").for_each(|a| a.used = 9.0);
        s.set_library(Arc::new(l));
        assert_eq!((name(&s, 0), s.body.lit.map(|l| name(&s, l))), ("Заметки".into(), Some("Браузер".into())));
    }

    #[test]
    fn a_command_that_is_too_long_is_not_run_in_part() {
        let run_of = |s: &Spotlight| s.body.rows.iter().any(|r| matches!(r.deal, Deal::Act(Act::Do(Task::Run(_)))));
        let path = format!("C:\\{}\\old", "folder\\".repeat(40));
        let mut s = new(View::All);
        s.insert(&format!("> rd /s /q {path}"));
        assert!(!run_of(&s), "{:?}", names(&s));
        s.insert("> rd /s /q ");
        assert!(run_of(&s));
        s.insert(&path);
        assert!(!run_of(&s), "{:?}", names(&s));
        press(&mut s, Key::Left);
        press(&mut s, Key::End);
        assert!(run_of(&s) && s.field.at_end(), "it is a command as it stands there");
        s.insert("C:\\a");
        assert!(run_of(&s) && s.field.text() == "> rd /s /q C:\\a");
        // A search may well be for the beginning of something.
        let mut s = new(View::All);
        s.insert(&"отчет ".repeat(100));
        assert!(s.field.text().starts_with("отчет отчет"));
    }

    #[test]
    fn it_finds_settings_sums_and_words_from_the_other_keyboard() {
        let mut s = new(View::All);
        s.insert("pder");
        assert_eq!(names(&s), ["Звук"]);
        assert_eq!(press(&mut s, Key::Enter), [Act::Find(1, "pder".into()), Act::Page("ms-settings:sound"), Act::Close]);
        s.field.set("");
        s.insert("ghbdtn");
        assert_eq!(names(&s), ["Привет"]);
        s.field.set("");
        s.insert("12*3,5");
        assert_eq!((names(&s)[0], s.body.rows[0].kind), ("42", Kind::Sum));
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [Act::Copy("42".into()), Act::Close]);
        s.field.set("");
        s.insert("ьььь");
        assert!(names(&s).is_empty() && s.body.message.is_some() && s.goal() > 0.0);
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), []);
    }

    #[test]
    fn an_old_answer_never_replaces_a_newer_one() {
        let mut s = new(View::All);
        s.deeds.clear();
        s.insert("о");
        s.insert("т");
        assert_eq!(s.asked, 2);
        s.take(2, vec![file("Отчет")]);
        s.take(1, vec![file("Отпуск")]);
        assert_eq!(names(&s), ["Отчет"]);
        // One that is only not the latest yet is better than nothing, as far as it fits.
        s.insert("ч");
        s.insert("ет");
        s.take(3, vec![file("Отчет за год"), file("Отчество")]);
        assert_eq!(names(&s), ["Отчет за год"]);
        // But what was looked for is not what is recent.
        s.set_view(View::Files);
        press(&mut s, Key::Escape);
        s.take(s.asked - 1, vec![file("Отчет")]);
        assert!(names(&s).is_empty());
        s.take(s.asked, vec![file("Вчерашнее")]);
        assert_eq!(names(&s), ["Вчерашнее"]);
    }

    #[test]
    fn a_kind_can_be_chosen_alone() {
        let mut s = new(View::All);
        s.deeds.clear();
        s.insert("за");
        s.take(1, (0..30).map(|i| file(&format!("Заказ {i}"))).collect());
        run(&mut s, 1.0);
        assert_eq!(s.body.len(), 11, "not more than ten files next to the rest");
        assert_eq!(s.goal(), s.tall - HEIGHT);
        let chips = s.chips(&s.body, &mut Text::new());
        let (kind, r) = chips[1];
        assert_eq!(kind, Kind::File);
        click(&mut s, r.cx(), r.cy());
        assert_eq!((s.body.len(), s.body.chosen), (30, Some(Kind::File)));
        click(&mut s, r.cx(), r.cy());
        assert_eq!(s.body.len(), 11);
    }

    #[test]
    fn keys_walk_over_rows_and_programs() {
        let mut s = new(View::Files);
        assert_eq!(s.acts(), [Act::Find(1, String::new())]);
        s.take(1, (0..30).map(|i| file(&i.to_string())).collect());
        run(&mut s, 1.0);
        assert_eq!(s.body.lit, Some(0));
        press(&mut s, Key::Up);
        assert_eq!(s.body.lit, Some(0));
        press(&mut s, Key::PageDown);
        press(&mut s, Key::PageDown);
        assert_eq!(s.body.lit, Some(18));
        let r = s.body.place(18).shift(0.0, -s.body.scroll);
        assert!(r.y >= CHIPS && r.bottom() <= s.goal(), "it is scrolled into sight");
        (0..5).for_each(|_| drop(press(&mut s, Key::PageUp)));
        assert_eq!((s.body.lit, s.body.scroll), (Some(0), 0.0));

        // Three suggestions, one browser, three for work, five games of seven, and the rest.
        let mut s = new(View::Apps);
        assert_eq!((s.body.lit, s.body.sections.len()), (None, 5));
        press(&mut s, Key::Down);
        press(&mut s, Key::Right);
        press(&mut s, Key::Right);
        assert_eq!(s.body.lit, Some(2));
        press(&mut s, Key::Down);
        assert_eq!(s.body.lit, Some(3), "the nearest one in a shorter row");
        press(&mut s, Key::PageDown);
        assert_eq!(s.body.lit, Some(12));
        assert!(s.body.scroll > 0.0);
        assert!(matches!(&press(&mut s, Key::Enter)[0], Act::App { target, .. } if target == "Привет"));
        (0..9).for_each(|_| drop(press(&mut s, Key::Up)));
        assert_eq!((s.body.lit, s.body.scroll), (None, 0.0));
    }

    #[test]
    fn a_section_unfolds_and_folds() {
        let mut s = new(View::Apps);
        let games = s.body.sections.iter().position(|x| x.part == Part::Group(Group::Games)).unwrap();
        s.wheel(-100.0);
        run(&mut s, 1.0);
        let r = s.link(&s.body.sections[games]).shift(0.0, -s.glide.value);
        let (before, height) = (s.body.len(), s.body.height);
        click(&mut s, r.cx(), r.cy());
        assert_eq!((s.body.len(), s.body.height), (before + 2, height + MORE_ROW));
        run(&mut s, 1.0);
        let r = s.link(&s.body.sections[games]).shift(0.0, -s.glide.value);
        click(&mut s, r.cx(), r.cy());
        assert_eq!(s.body.len(), before);
        // All by name, and only what fits.
        let r = s.sort_button().unwrap();
        click(&mut s, r.cx(), r.cy());
        assert_eq!(s.body.sections.len(), 2);
        s.insert("игра");
        assert_eq!((s.body.sections.len(), s.body.len(), s.body.lit), (1, 7, Some(0)));
    }

    #[test]
    fn keys_change_the_view_and_escape_clears_first() {
        let mut s = new(View::All);
        for view in [View::Apps, View::Files, View::Actions, View::All] {
            press(&mut s, Key::Tab);
            assert_eq!(s.view, view);
        }
        press(&mut s, Key::View(View::Files));
        assert_eq!(s.view, View::Files);
        press(&mut s, Key::Backspace);
        assert_eq!(s.view, View::All);
        s.insert("за");
        s.acts();
        assert_eq!(press(&mut s, Key::Escape), []);
        assert!(s.field.is_empty());
        assert_eq!(press(&mut s, Key::Escape), [Act::Close]);
        s.close();
        s.insert("поздно");
        assert!(s.field.is_empty() && !s.gone());
        run(&mut s, HIDE + 0.01);
        assert!(s.gone() && s.opacity() == 0.0);
    }

    #[test]
    fn what_goes_on_can_be_taken_over() {
        let mut s = new(View::All);
        s.insert("зам");
        assert_eq!(s.completion(), Some(("Заметки".into(), true)));
        press(&mut s, Key::Right);
        assert_eq!(s.field.text(), "Заметки");
        s.field.set("");
        s.insert("eynote");
        assert_eq!(s.completion(), Some(("Keynote".into(), false)));
        press(&mut s, Key::Right);
        assert_eq!(s.field.text(), "eynote");
        press(&mut s, Key::SelectAll);
        s.acts();
        assert_eq!(press(&mut s, Key::Cut)[0], Act::Copy("eynote".into()));
        assert_eq!(s.goal(), 0.0);
        assert!(s.ghost.is_some(), "it fades and is not gone at once");
    }

    const NOW: State = State { loud: Some(true), dark: false, quiet: Some(false), now: 12 * 3600 };

    /// One that knows some folders and how things are, for the actions.
    fn able() -> Spotlight {
        let mut l = (*library()).clone();
        l.places = ["Рабочий стол", "Документы", "Загрузки"].map(|n| (n.to_string(), PathBuf::from(format!("C:\\{n}")))).into();
        let mut s = Spotlight::new(View::All, Arc::new(l), SCREEN, SCREEN.1 - 80.0, 0);
        s.equip(true, None, NOW);
        run(&mut s, 1.5);
        s
    }

    /// As `run`, with the places of the words worked out as the window does it.
    fn go_on(s: &mut Spotlight, seconds: f32) {
        let mut text = Text::new();
        (0..(seconds * 1000.0).round() as usize).for_each(|_| {
            s.arrange(&mut text);
            s.step(0.001);
        });
    }

    #[test]
    fn two_letters_are_an_action_and_enter_asks_for_what_it_needs() {
        let mut s = able();
        s.insert("дн");
        assert_eq!((names(&s)[0], s.body.rows[0].key, s.body.rows[0].fit), ("Добавить напоминание", "дн", MEANT));
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [], "it asks first");
        go_on(&mut s, 1.0);
        assert_eq!((s.form.as_ref().map(|f| f.deed), s.goal()), (Some(Deed::Reminder), 0.0));
        s.insert("Полить цветы");
        go_on(&mut s, 0.1);
        assert!(!s.ended && s.body.rows.is_empty(), "not while somebody may still be writing");
        go_on(&mut s, 0.15);
        assert_eq!((s.ended, names(&s), s.body.lit), (true, vec!["Добавить напоминание"], Some(0)));
        assert_eq!(press(&mut s, Key::Enter), [Act::Do(Task::Remind { text: "Полить цветы".into(), wait: 900 }), Act::Close]);
        // The same letters on the other keyboard, and Tab instead of Enter.
        let mut s = able();
        s.insert("Yg");
        assert_eq!(names(&s)[0], "Написать письмо");
        press(&mut s, Key::Tab);
        assert_eq!(s.form.as_ref().map(|f| f.deed), Some(Deed::Mail));
        // Escape goes back to the letters, and only then clears them.
        press(&mut s, Key::Escape);
        assert!(s.form.is_none() && s.field.text() == "Yg" && s.body.len() > 0);
    }

    #[test]
    fn a_program_that_is_used_keeps_its_letters() {
        let named = |used: f32| {
            let app = App { id: "a".into(), target: "a".into(), name: "Пткань".into(), icon: None, group: Group::Other, used, key: Name::new("Пткань") };
            let mut s = Spotlight::new(View::All, Arc::new(Library { apps: vec![app], ..Library::default() }), SCREEN, SCREEN.1 - 80.0, 0);
            s.insert("пт");
            names(&s).into_iter().map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(named(0.0), ["Поставить таймер", "Пткань"]);
        assert_eq!(named(4.0), ["Пткань", "Поставить таймер"]);
    }

    #[test]
    fn what_needs_nothing_is_done_at_once() {
        let mut s = able();
        s.insert("зэ");
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [Act::Do(Task::Lock), Act::Close]);
        s.field.set("");
        s.insert("> ipconfig /all");
        assert_eq!(names(&s), ["ipconfig /all"]);
        assert_eq!(press(&mut s, Key::Enter), [Act::Do(Task::Run("ipconfig /all".into())), Act::Close], "and no file is looked for");
        // With the actions switched off none of this is there.
        s.equip(false, None, NOW);
        s.field.set("");
        s.insert("зэ");
        assert!(names(&s).is_empty() && s.buttons == [View::Apps, View::Files]);
    }

    #[test]
    fn a_letter_is_written_from_blank_to_blank() {
        let mut s = able();
        s.insert("письмо");
        press(&mut s, Key::Enter);
        go_on(&mut s, 1.0);
        s.insert("Привет");
        s.acts();
        // Enter goes on as long as something is missing.
        assert_eq!(press(&mut s, Key::Enter), []);
        assert_eq!(s.form.as_ref().unwrap().at, 1);
        s.insert("anna@example.com");
        press(&mut s, Key::Tab);
        assert_eq!(s.form.as_ref().unwrap().at, 2);
        s.insert("Встреча");
        go_on(&mut s, 0.5);
        let f = s.form.as_ref().unwrap();
        assert_eq!((f.outcome(&s.known()).as_deref(), s.ended), (Some("Открыть черновик"), true));
        // The words at the end are a button.
        let r = f.said.expect("there is room").shift(s.left, s.top);
        s.acts();
        assert_eq!(click(&mut s, r.cx(), r.cy()), [Act::Do(Task::Mail { to: "anna@example.com".into(), subject: "Встреча".into(), text: "Привет".into() }), Act::Close]);
        // A click into a blank goes there; Backspace in an empty one goes back.
        let r = s.form.as_ref().unwrap().place(0).unwrap().shift(s.left, s.top);
        click(&mut s, r.right() - 3.0, r.cy());
        assert_eq!((s.form.as_ref().unwrap().at, s.line_of_text().at_end()), (0, true));
        press(&mut s, Key::SelectAll);
        press(&mut s, Key::Backspace);
        press(&mut s, Key::Backspace);
        assert!(s.form.is_none() && s.field.text() == "письмо");
    }

    #[test]
    fn what_a_blank_can_be_is_suggested() {
        let mut s = able();
        s.insert("создать папку");
        press(&mut s, Key::Enter);
        go_on(&mut s, 1.0);
        s.insert("Отпуск");
        assert!(names(&s).is_empty());
        press(&mut s, Key::Tab);
        assert_eq!((names(&s), s.body.lit), (vec!["Рабочий стол", "Документы", "Загрузки"], None), "what is there is fine already");
        s.insert("доку");
        assert_eq!((names(&s), s.body.lit), (vec!["Документы"], Some(0)));
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [], "it is only taken over");
        assert_eq!(s.line_of_text().text(), "Документы");
        assert_eq!(press(&mut s, Key::Enter), [Act::Do(Task::Folder { name: "Отпуск".into(), folder: "C:\\Документы".into() }), Act::Close]);
        // A page of the settings by any of its names.
        let mut s = able();
        s.insert("он");
        press(&mut s, Key::Enter);
        s.insert("зву");
        assert_eq!(names(&s), ["Звук"]);
        press(&mut s, Key::Enter);
        s.acts();
        assert_eq!(press(&mut s, Key::Enter), [Act::Page("ms-settings:sound"), Act::Close]);
    }

    #[test]
    fn a_search_becomes_an_action_as_on_the_mac() {
        // The lower edge in frames 346 to 372 of "Quick Keys", which begins to move after frame 346.
        let seen = [(348, 0.090), (350, 0.325), (352, 0.583), (354, 0.783), (356, 0.912), (358, 0.980), (360, 1.0), (364, 0.980)];
        let mut s = able();
        s.insert("дн");
        s.take(s.asked, (0..4).map(|i| file(&format!("Дневник {i}"))).collect());
        run(&mut s, 1.0);
        let open = s.top + HEIGHT + s.goal();
        press(&mut s, Key::Enter);
        let mut text = Text::new();
        s.arrange(&mut text);
        let field = s.top + HEIGHT;
        // There the lowest point, 21 pixels past the end of a way of 591, is 1.
        let most = 1.0 + 21.0 / 591.0;
        follows(&mut s, &seen.map(|(f, p)| (HOLD + (f as f32 - 346.3) / 60.0, p * most)), (open, field), 0.05, |s| s.plate().bottom());
    }

    #[test]
    fn suggestions_open_and_go_as_on_the_mac() {
        // Scene 63: the edge goes 133 pixels down for a single name; scene 64: and up again.
        let opened = [(425, 0.128), (427, 0.609), (429, 0.895), (431, 1.030), (433, 1.090), (435, 1.105), (437, 1.090), (439, 1.053), (441, 1.030), (445, 1.008), (449, 1.0)];
        let closed = [(483, 0.175), (485, 0.453), (487, 0.723), (489, 0.912), (491, 1.022), (493, 1.066), (495, 1.073), (497, 1.058), (499, 1.007), (503, 0.985), (511, 1.0)];
        let mut s = able();
        s.insert("создать папку");
        press(&mut s, Key::Enter);
        go_on(&mut s, 1.0);
        s.insert("О");
        press(&mut s, Key::Tab);
        s.form.as_mut().unwrap().edit(|e| e.set("Документы"));
        s.wants_ideas = false;
        s.rethink();
        go_on(&mut s, 1.0);
        (s.ended, s.idle) = (false, -100.0);
        s.refresh(false);
        go_on(&mut s, 1.0);
        let field = s.top + HEIGHT;
        assert_eq!(s.plate().bottom(), field);
        s.form.as_mut().unwrap().edit(Field::select_all);
        s.insert("З");
        s.arrange(&mut Text::new());
        let open = s.top + HEIGHT + s.goal();
        s.idle = -100.0;
        follows(&mut s, &opened.map(|(f, p)| ((f as f32 - 423.2) / 60.0, p)), (field, open), 0.06, |s| s.plate().bottom());
        go_on(&mut s, 1.0);
        s.wants_ideas = false;
        s.rethink();
        follows(&mut s, &closed.map(|(f, p)| ((f as f32 - 481.0) / 60.0, p)), (open, field), 0.03, |s| s.plate().bottom());
    }

    #[test]
    fn another_line_is_there_at_once() {
        // Scene 61: from one frame to the next the lower edge is 78 pixels further down.
        let mut s = able();
        s.insert("письмо");
        press(&mut s, Key::Enter);
        go_on(&mut s, 1.0);
        let mut text = Text::new();
        for _ in 0..60 {
            s.insert("о");
            let before = s.plate().h;
            s.arrange(&mut text);
            s.step(0.001);
            if s.form.as_ref().unwrap().lines == 2 {
                assert!((s.plate().h - before - 78.0 / 1.775).abs() < 1.5, "{} {before}", s.plate().h);
                return;
            }
            assert_eq!(s.plate().h, before);
        }
        panic!("it never needed another line");
    }

    #[test]
    fn what_is_turned_round_says_what_can_be_done_next() {
        // Scene 176: the colour is there after a tenth of a second, the other name after 0.4, and then the colour goes.
        let mut s = able();
        s.insert("вз");
        s.acts();
        assert_eq!(names(&s)[0], "Выключить звук");
        assert_eq!(press(&mut s, Key::Enter), [Act::Do(Task::Sound(false))]);
        run(&mut s, 0.11);
        assert_eq!(s.tint(Deed::Sound), 1.0);
        s.set_state(State { loud: Some(false), ..NOW });
        assert_eq!(names(&s)[0], "Выключить звук");
        run(&mut s, 0.3);
        assert_eq!((names(&s)[0], s.tint(Deed::Sound)), ("Включить звук", 1.0));
        assert_eq!(s.acts(), []);
        run(&mut s, 0.6);
        assert_eq!((s.tint(Deed::Sound), s.acts()), (0.0, vec![Act::Close]));
        // If Windows did not do it, it does not say that it did.
        let mut s = able();
        s.insert("вз");
        press(&mut s, Key::Enter);
        run(&mut s, 0.5);
        assert_eq!(names(&s)[0], "Выключить звук");
    }

    #[test]
    fn what_was_copied_can_be_found_again() {
        let clip = |id, text: &str| Clip { id, text: text.into(), note: "Текст".into(), files: false };
        let mut s = able();
        press(&mut s, Key::View(View::Clips));
        assert_eq!(s.view, View::All, "nobody has asked for that to be kept");
        s.equip(true, Some(Arc::new(vec![clip(3, "адрес: Невский, 1"), clip(2, "Привет")])), NOW);
        press(&mut s, Key::View(View::Clips));
        assert_eq!(names(&s), ["адрес: Невский, 1", "Привет"]);
        s.insert("прив");
        assert_eq!(press(&mut s, Key::Enter), [Act::Clip(2), Act::Close]);
        s.set_clips(Arc::default());
        press(&mut s, Key::Escape);
        assert!(names(&s).is_empty() && s.body.message.is_some());
    }

    #[test]
    fn all_actions_are_behind_their_button() {
        let mut s = able();
        press(&mut s, Key::View(View::Actions));
        assert_eq!((names(&s).len(), s.body.heading), (Deed::ALL.len(), Some("Действия")));
        assert!(s.acts().iter().all(|a| !matches!(a, Act::Find(..))));
        s.insert("снимок");
        assert_eq!(names(&s), ["Сделать снимок экрана"]);
    }

    #[test]
    fn an_action_is_drawn_within_its_window() {
        let mut text = Text::new();
        for dark in [false, true] {
            let mut s = able();
            let win = s.window();
            let mut c = Canvas::new(win.w.ceil() as i32, win.h.ceil() as i32);
            let panes = Panes::new(&Backdrop::flat([200, 180, 160]), dark, c.w, c.h);
            s.insert("нп");
            run(&mut s, 0.5);
            s.paint(&mut c, &mut text, &panes, 1.0);
            press(&mut s, Key::Enter);
            for step in 0..40 {
                s.arrange(&mut text);
                s.step(0.02);
                if step > 25 {
                    s.insert("текст ");
                }
                s.paint(&mut c, &mut text, &panes, 1.0);
                assert!((0..c.h).all(|y| c.px[(y * c.w) as usize][3] < 12 && c.px[(y * c.w + c.w - 1) as usize][3] < 12));
            }
        }
    }

    #[test]
    fn the_pointer_lights_only_when_it_moves() {
        let mut text = Text::new();
        let mut s = new(View::All);
        s.insert("note");
        run(&mut s, 1.0);
        let r = s.body.place(1).shift(s.left, s.top + HEIGHT);
        s.point(r.cx(), r.cy(), false, &mut text);
        s.point(r.cx(), r.cy(), false, &mut text);
        assert_eq!(s.body.lit, Some(0));
        s.point(r.cx() + 2.0, r.cy(), false, &mut text);
        assert_eq!(s.body.lit, Some(1));
        press(&mut s, Key::Up);
        s.point(r.cx() + 2.0, r.cy(), false, &mut text);
        assert_eq!(s.body.lit, Some(0));
        s.acts();
        assert!(matches!(&click(&mut s, r.cx(), r.cy())[0], Act::App { target, .. } if target == "Keynote"));
    }

    #[test]
    fn the_caret_stays_in_the_field_and_follows_a_click() {
        let mut text = Text::new();
        let mut s = new(View::All);
        s.insert("мир труд май");
        let x = s.left + TEXT_AT + Spotlight::wide("мир ", &mut text) + 1.0;
        s.press(x, s.top + 20.0, false, &mut text);
        assert_eq!(s.field.caret(), "мир ".len());
        s.point(x, s.top + 20.0, true, &mut text);
        s.point(s.left + 600.0, s.top + 20.0, true, &mut text);
        assert_eq!(s.field.selected(), "труд май");
        // A long text is pushed so far that the caret can be seen, at either end.
        s.insert(&"длинный текст ".repeat(9));
        let win = s.window();
        let mut c = Canvas::new(win.w.ceil() as i32, win.h.ceil() as i32);
        let panes = Panes::new(&Backdrop::flat([200, 200, 200]), false, c.w, c.h);
        for key in [Key::End, Key::Home, Key::End] {
            press(&mut s, key);
            s.paint(&mut c, &mut text, &panes, 1.0);
            let x = Spotlight::wide(&s.field.text()[..s.field.caret()], &mut text) - s.pushed.get();
            assert!((-0.1..=WIDTH - TEXT_AT - 20.0).contains(&x), "{x}");
        }
    }
}
