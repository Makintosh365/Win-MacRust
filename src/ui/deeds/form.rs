//! The sentence an action becomes: words, and blanks that are written into. It grows with what is written, goes on to the
//! next line, and says at its end what will happen.
//!
//! Measured on scenes 60 to 65 and 71 to 72: frames 199, 314 to 379, 447 and 581 of "Send Email" and 489 of "Quick Keys",
//! on which a point is 1.775 pixels.

use std::cell::Cell;
use std::path::PathBuf;

use super::{Deed, LETTER, Task, mailto, when};
use crate::gfx::canvas::Rect;
use crate::gfx::text::{Text, Weight};
use crate::ui::field::Field;
use crate::ui::t;

/// The size of the letters, as in the field for searching.
pub const TEXT: f32 = 24.0;
/// The middle of the first line, and from one line to the next.
const MIDDLE: f32 = 28.0;
pub const LINE: f32 = 41.7;
/// What a second line adds to the height, more than its own.
const FOOT: f32 = 1.3;
/// A blank: how high, how round, and the room before and after what is in it.
pub const HIGH: f32 = 35.5;
pub const ROUND: f32 = 9.0;
const BEFORE: f32 = 8.5;
const AFTER: f32 = 9.0;
/// From a blank to the next word, from a word to the next blank, and from the beginning of a further line to either.
const TO_WORD: f32 = 5.6;
const TO_BLANK: f32 = 8.5;
const INDENT: (f32, f32) = (5.0, 1.4);
/// Where the first line begins and where every line ends, from the left edge of the panel.
const FROM: f32 = 60.0;
const TO: f32 = 626.0;
/// The dash and the words for what will happen, from the end of the last blank, and the size of those.
pub const DASH: f32 = 10.7;
pub const SAID: f32 = 34.4;
pub const SMALL: f32 = 15.0;
/// So long nothing may be written before the end of the sentence comes: in the recording it never came between two letters.
pub const SETTLE: f32 = 0.20;

/// What belongs into a blank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Text,
    Address,
    /// A moment, or how long something takes.
    When,
    Span,
    /// One of the folders that everybody knows, or a page of the settings: only what there is.
    Place,
    Page,
}

impl What {
    /// Whether something has to be chosen from a list.
    pub fn is_choice(self) -> bool {
        matches!(self, What::Place | What::Page)
    }
}

#[derive(Clone, Debug)]
pub struct Blank {
    /// Stands there while nothing is written.
    pub hint: &'static str,
    pub what: What,
    /// Nothing can be done without it.
    needed: bool,
    /// It is only there once the sentence needs another line, or once it is its turn.
    late: bool,
    pub field: Field,
    /// How far a text that is too long is pushed to the left.
    pub pushed: Cell<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Word(&'static str),
    Blank(usize),
}

/// A piece in its place, counted from the upper left corner of the panel.
#[derive(Clone, Copy, Debug)]
pub struct Laid {
    pub piece: Piece,
    pub rect: Rect,
}

pub struct Form {
    pub deed: Deed,
    pieces: Vec<Piece>,
    pub blanks: Vec<Blank>,
    /// The blank that is written into.
    pub at: usize,
    pub laid: Vec<Laid>,
    pub lines: usize,
    /// The ones that come late have come.
    all: bool,
    stale: bool,
    /// Where the words for what will happen are, if there is room for them.
    pub said: Option<Rect>,
}

/// Whether an action has to know something first.
pub fn has(deed: Deed) -> bool {
    !sentence(deed).0.is_empty()
}

/// The words of an action and its blanks, in Russian and in English.
pub fn sentence(deed: Deed) -> (Vec<Piece>, Vec<Blank>) {
    use Piece::{Blank as B, Word};
    let blank = |hint, what| Blank { hint, what, needed: true, late: false, field: Field::default(), pushed: Cell::new(0.0) };
    let set = |hint, what, with: &str| {
        let mut b = blank(hint, what);
        b.field.set(with);
        b
    };
    let place = |name| set(t("Папка", "Folder"), What::Place, name);
    match deed {
        Deed::Mail => {
            let message = Blank { needed: false, ..blank(t("Сообщение", "Message"), What::Text) };
            let subject = Blank { needed: false, late: true, ..blank(t("Тема", "Subject"), What::Text) };
            (vec![Word(t("Написать", "Write")), B(0), Word(t("для", "to")), B(1), Word(t("с темой", "with")), B(2)], vec![message, blank(t("Получатели", "Recipients"), What::Address), subject])
        }
        Deed::Reminder => (vec![Word(t("Напомнить", "Remind me")), B(0), B(1)], vec![blank(t("О чем", "About"), What::Text), set(t("Когда", "When"), What::When, when::ideas(true)[1])]),
        Deed::Timer => (vec![Word(t("Таймер на", "Set timer for")), B(0)], vec![set(t("Время", "Time"), What::Span, when::ideas(false)[2])]),
        Deed::Note => (vec![Word(t("Записать", "Save")), B(0), Word(t("в", "to")), B(1)], vec![blank(t("Заметка", "Note"), What::Text), place(t("Документы", "Documents"))]),
        Deed::Folder => (vec![Word(t("Создать папку", "Create folder")), B(0), Word(t("в", "in")), B(1)], vec![blank(t("Имя", "Name"), What::Text), place(t("Рабочий стол", "Desktop"))]),
        Deed::Page => (vec![Word(t("Открыть", "Open")), B(0)], vec![blank(t("Раздел настроек", "Settings page"), What::Page)]),
        _ => (Vec::new(), Vec::new()),
    }
}

/// What the blanks can be filled with.
pub struct Known<'a> {
    pub places: &'a [(String, PathBuf)],
    pub pages: &'a [super::super::spotlight::Page],
    pub now: u32,
}

impl Form {
    pub fn new(deed: Deed) -> Option<Form> {
        let (pieces, mut blanks) = sentence(deed);
        if blanks.is_empty() {
            return None;
        }
        // What stands there already is written over by the first letter.
        blanks[0].field.select_all();
        Some(Form { deed, pieces, blanks, at: 0, laid: Vec::new(), lines: 1, all: false, stale: true, said: None })
    }

    pub fn blank(&self) -> &Blank {
        &self.blanks[self.at]
    }

    /// Does something to the text of the blank. Returns whether that is another one now.
    pub fn edit(&mut self, f: impl FnOnce(&mut Field)) -> bool {
        self.stale = true;
        let before = self.blanks[self.at].field.clone();
        f(&mut self.blanks[self.at].field);
        // More than there is room for, or than a letter may hold, is not taken at all: what is missing at the end of a note
        // nobody would see before it is needed.
        if self.blanks[self.at].field.is_cut() || self.deed == Deed::Mail && self.letter().len() > LETTER {
            self.blanks[self.at].field = before;
            return false;
        }
        self.blanks[self.at].field.text() != before.text()
    }

    fn letter(&self) -> String {
        let text = |i: usize| self.blanks[i].field.text();
        mailto(text(1), text(2), text(0))
    }

    /// Goes to another blank. Returns whether it is there.
    pub fn go(&mut self, to: usize) -> bool {
        if to >= self.blanks.len() {
            return false;
        }
        self.at = to;
        self.all |= self.blanks[to].late;
        self.blanks[to].field.select_all();
        self.stale = true;
        true
    }

    fn has_all(&self, k: &Known) -> bool {
        self.blanks.iter().all(|b| !b.needed && b.what == What::Text || self.is_fine(b, k))
    }

    /// Whether what is in a blank can be used.
    pub fn is_fine(&self, b: &Blank, k: &Known) -> bool {
        let text = b.field.text().trim();
        match b.what {
            What::Text | What::Address => !text.is_empty(),
            What::When => when::parse(text, k.now).is_some(),
            What::Span => when::span(text).is_some(),
            What::Place => k.places.iter().any(|p| p.0 == text),
            What::Page => k.pages.iter().any(|p| p.name == text),
        }
    }

    /// The first blank that still has to be filled.
    pub fn missing(&self, k: &Known) -> Option<usize> {
        self.blanks.iter().position(|b| b.needed && !self.is_fine(b, k))
    }

    /// What is to be done, once everything about it is known.
    pub fn task(&self, k: &Known) -> Option<Task> {
        if !self.has_all(k) {
            return None;
        }
        let text = |i: usize| self.blanks[i].field.text().trim().to_string();
        let folder = |i: usize| k.places.iter().find(|p| p.0 == text(i)).map(|p| p.1.clone());
        Some(match self.deed {
            Deed::Mail => Task::Mail { text: text(0), to: text(1), subject: text(2) },
            Deed::Reminder => Task::Remind { text: text(0), wait: when::parse(&text(1), k.now)? },
            Deed::Timer => Task::Timer { wait: when::span(&text(0))? },
            Deed::Note => Task::Note { text: text(0), folder: folder(1)? },
            Deed::Folder => Task::Folder { name: text(0), folder: folder(1)? },
            Deed::Page => Task::Page(k.pages.iter().find(|p| p.name == text(0))?.uri),
            _ => return None,
        })
    }

    /// What will happen, in words.
    pub fn outcome(&self, k: &Known) -> Option<String> {
        Some(match self.task(k)? {
            Task::Mail { .. } => t("Открыть черновик", "Open Draft").into(),
            Task::Remind { wait, .. } => format!("{} {}", t("Напомнить", "Remind"), when::say(wait, k.now)),
            Task::Timer { wait } => format!("{} {}", t("Прозвенит", "Goes off"), when::say(wait, k.now)),
            Task::Note { .. } => t("Сохранить", "Save").into(),
            Task::Folder { .. } => t("Создать", "Create").into(),
            _ => t("Открыть", "Open").into(),
        })
    }

    /// What is suggested for the blank.
    pub fn ideas(&self, k: &Known) -> Vec<String> {
        use crate::ui::find::{Name, Query, WORD};
        let b = self.blank();
        let query = Query::new(b.field.text());
        let named: Vec<String> = match b.what {
            What::Text | What::Address => return Vec::new(),
            What::When | What::Span => when::ideas(b.what == What::When).iter().map(|s| s.to_string()).collect(),
            What::Place => k.places.iter().map(|p| p.0.clone()).collect(),
            What::Page => k.pages.iter().map(|p| p.name.to_string()).collect(),
        };
        // What is there but selected is about to be written over: then everything there is can be chosen.
        let whole = query.is_empty() || b.field.selected() == b.field.text();
        let most = if b.what == What::Page { 6 } else { 5 };
        if whole {
            return named.into_iter().take(most).collect();
        }
        if named.iter().any(|n| n == b.field.text().trim()) {
            return Vec::new();
        }
        let mut fit: Vec<(u8, String)> = match b.what {
            // Pages are also known by other words.
            What::Page => k.pages.iter().filter_map(|p| Some((p.keys.iter().filter_map(|n| query.fit(n)).max()?, p.name.to_string()))).collect(),
            _ => named.into_iter().filter_map(|n| Some((query.fit(&Name::new(&n))?, n))).filter(|f| f.0 >= WORD || b.what == What::Place).collect(),
        };
        fit.sort_by_key(|f| std::cmp::Reverse(f.0));
        fit.into_iter().map(|f| f.1).take(most).collect()
    }

    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub fn refresh(&mut self) {
        self.stale = true;
    }

    /// How much higher the panel is than with a single line.
    pub fn extra(&self) -> f32 {
        if self.lines > 1 { (self.lines - 1) as f32 * LINE + FOOT } else { 0.0 }
    }

    /// Gives every piece its place; `outcome` are the words at the end.
    pub fn arrange(&mut self, outcome: Option<&str>, text: &mut Text) {
        self.stale = false;
        let late = self.blanks.iter().position(|b| b.late).filter(|_| !self.all);
        let end = |f: &Form| late.and_then(|l| f.pieces.iter().position(|p| *p == Piece::Blank(l))).map_or(f.pieces.len(), |i| i - 1);
        let short = end(self);
        let mut laid = self.lay(short, text);
        // Once another line is needed there is room for all of it.
        if short < self.pieces.len() && line_of(&laid) > 1 {
            self.all = true;
            laid = self.lay(self.pieces.len(), text);
        }
        self.lines = line_of(&laid);
        self.said = outcome.zip(laid.last()).and_then(|(words, l)| {
            let w = text.line(words, SMALL, Weight::Regular).width;
            let r = Rect::new(l.rect.right() + SAID, l.rect.y, w, l.rect.h);
            (r.right() <= TO).then_some(r)
        });
        self.laid = laid;
    }

    fn lay(&self, pieces: usize, text: &mut Text) -> Vec<Laid> {
        let mut all: Vec<Laid> = Vec::new();
        let (mut x, mut line) = (FROM, 0);
        for (i, piece) in self.pieces[..pieces].iter().enumerate() {
            let before = i.checked_sub(1).map(|b| self.pieces[b]);
            let (gap, wide, behind) = match piece {
                Piece::Word(w) => (if before.is_some() { TO_WORD } else { 0.0 }, text.line(w, TEXT, Weight::Regular).width, TO_BLANK),
                Piece::Blank(b) => {
                    let b = &self.blanks[*b];
                    let inside = if b.field.is_empty() { b.hint } else { b.field.text() };
                    // Two blanks may stand next to each other.
                    (if matches!(before, Some(Piece::Blank(_))) { TO_BLANK } else { 0.0 }, text.line(inside, TEXT, Weight::Regular).width + BEFORE + AFTER, 0.0)
                }
            };
            // The first blank stays behind its word, however long it is.
            if x + gap + wide + behind > TO + 0.01 && i > 1 {
                line += 1;
                x = FROM + if let Piece::Word(_) = piece { INDENT.0 } else { INDENT.1 };
            } else {
                x += gap;
            }
            let wide = if let Piece::Blank(_) = piece { wide.min(TO - x) } else { wide };
            all.push(Laid { piece: *piece, rect: Rect::new(x, MIDDLE + line as f32 * LINE - HIGH * 0.5, wide, HIGH) });
            x += wide + behind;
        }
        all
    }

    /// The place of a blank, if it is there yet.
    pub fn place(&self, blank: usize) -> Option<Rect> {
        self.laid.iter().find(|l| l.piece == Piece::Blank(blank)).map(|l| l.rect)
    }

    /// Where the text in a blank begins, and how much of it can be seen.
    pub fn inside(r: Rect) -> (f32, f32) {
        (r.x + BEFORE, r.w - BEFORE - AFTER)
    }

    /// The blank at a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.laid.iter().find_map(|l| if let Piece::Blank(b) = l.piece { l.rect.contains(x, y).then_some(b) } else { None })
    }
}

fn line_of(laid: &[Laid]) -> usize {
    laid.last().map_or(1, |l| ((l.rect.cy() - MIDDLE) / LINE).round() as usize + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Vec<(String, PathBuf)> {
        ["Рабочий стол", "Документы", "Загрузки"].iter().map(|n| (n.to_string(), PathBuf::from(format!("C:\\{n}")))).collect()
    }

    fn known(places: &[(String, PathBuf)]) -> Known<'_> {
        Known { places, pages: &[], now: 12 * 3600 }
    }

    fn write(f: &mut Form, what: &str) {
        f.edit(|e| e.insert(what));
        f.arrange(None, &mut Text::new());
    }

    #[test]
    fn the_pieces_stand_as_on_the_mac() {
        // Frame 199: the word at 498, its end at 602, the blank from 617 to 834 and 165 to 228, "to" from 844 to 882 and
        // the next blank at 897. The panel begins at 392 and 147.
        let near = |a: f32, px: f32| assert!((a - px / 1.775).abs() < 1.3, "{a} {}", px / 1.775);
        let mut f = Form::new(Deed::Mail).unwrap();
        f.arrange(None, &mut Text::new());
        let r: Vec<Rect> = f.laid.iter().map(|l| l.rect).collect();
        near(r[0].x, 498.0 - 392.0);
        near(r[1].x - r[0].right(), 617.0 - 602.0);
        near(r[1].y, 165.0 - 147.0);
        near(r[1].h, 228.0 - 165.0);
        near(r[2].x - r[1].right(), 844.0 - 834.0);
        near(r[3].x - r[2].right(), 897.0 - 882.0);
        assert_eq!((f.laid.len(), f.lines, f.extra()), (4, 1, 0.0), "nothing about a subject yet");
        // Frame 379: the second line, 74.5 below the first one, with its word at 507; the panel ends at 324 and not at 246.
        write(&mut f, "Мы можем встретиться и обсудить идеи?");
        let word = f.laid.iter().find(|l| l.piece == Piece::Word("для")).unwrap().rect;
        assert_eq!(f.lines, 2);
        near(word.x, 507.0 - 392.0);
        near(word.y - r[0].y, 74.5);
        near(f.extra(), 324.0 - 246.0);
        assert!(f.place(2).is_some(), "and with it the subject comes");
    }

    #[test]
    fn a_blank_grows_with_its_text_and_moves_the_rest_along() {
        let mut f = Form::new(Deed::Mail).unwrap();
        f.arrange(None, &mut Text::new());
        let hinted = f.place(1).unwrap().x;
        write(&mut f, "М");
        let short = f.place(1).unwrap().x;
        assert!(short < hinted - 50.0, "a single letter takes less room than the hint");
        write(&mut f, "ожно");
        assert!(f.place(1).unwrap().x > short + 20.0);
        // The line is full before anything goes on to the next one, and then the blank goes first and its word after it.
        let mut seen = Vec::new();
        for _ in 0..60 {
            write(&mut f, "о");
            let on = |p: Piece| f.laid.iter().find(|l| l.piece == p).map(|l| (l.rect.y > 40.0) as u8);
            seen.push((on(Piece::Word("для")).unwrap(), on(Piece::Blank(1)).unwrap()));
            assert!(f.laid.iter().all(|l| l.rect.right() <= TO + 0.1), "{:?}", f.laid);
        }
        seen.dedup();
        assert_eq!(seen, [(0, 0), (0, 1), (1, 1)]);
        // Once it is as wide as the line its text is pushed and it stays there.
        assert_eq!((f.lines, f.place(0).unwrap().right()), (2, TO));
    }

    #[test]
    fn nothing_happens_before_all_is_known() {
        let p = places();
        let mut f = Form::new(Deed::Reminder).unwrap();
        assert_eq!((f.missing(&known(&p)), f.task(&known(&p))), (Some(0), None));
        write(&mut f, "Полить цветы ");
        assert_eq!(f.task(&known(&p)), Some(Task::Remind { text: "Полить цветы".into(), wait: 900 }));
        assert_eq!(f.outcome(&known(&p)).unwrap(), "Напомнить в 12:15");
        assert!(f.go(1) && !f.go(2));
        write(&mut f, "когда-нибудь");
        assert_eq!((f.missing(&known(&p)), f.outcome(&known(&p))), (Some(1), None));
        let mut f = Form::new(Deed::Timer).unwrap();
        assert_eq!(f.task(&known(&p)), Some(Task::Timer { wait: 600 }));
        write(&mut f, "5");
        assert_eq!(f.task(&known(&p)), Some(Task::Timer { wait: 300 }), "the first letter has written over what was there");
        let mut f = Form::new(Deed::Mail).unwrap();
        write(&mut f, "Привет");
        assert_eq!(f.missing(&known(&p)), Some(1));
        f.go(1);
        write(&mut f, "anna@example.com");
        assert_eq!(f.task(&known(&p)), Some(Task::Mail { to: "anna@example.com".into(), subject: String::new(), text: "Привет".into() }));
    }

    #[test]
    fn a_folder_has_to_be_one_that_is_there() {
        let p = places();
        let mut f = Form::new(Deed::Folder).unwrap();
        write(&mut f, "Отпуск");
        assert_eq!(f.task(&known(&p)), Some(Task::Folder { name: "Отпуск".into(), folder: "C:\\Рабочий стол".into() }));
        f.go(1);
        assert_eq!(f.ideas(&known(&p)).len(), 3, "all of them while the old one is selected");
        write(&mut f, "док");
        assert_eq!((f.ideas(&known(&p)), f.task(&known(&p))), (vec!["Документы".to_string()], None));
        f.edit(|e| e.set("Документы"));
        assert!(f.ideas(&known(&p)).is_empty() && f.task(&known(&p)).is_some());
    }

    #[test]
    fn a_note_is_kept_whole_or_not_at_all() {
        let mut f = Form::new(Deed::Note).unwrap();
        assert!(!f.edit(|e| e.insert(&"слово ".repeat(100))), "whoever has pasted it would not see that most of it is missing");
        assert!(f.blank().field.is_empty());
        assert!(f.edit(|e| e.insert("Купить молоко")) && !f.edit(|e| e.insert(&"!".repeat(300))));
        assert_eq!(f.blank().field.text(), "Купить молоко");
    }

    #[test]
    fn a_letter_takes_no_more_than_windows_hands_over() {
        let mut f = Form::new(Deed::Mail).unwrap();
        f.edit(|e| e.insert(&"ы".repeat(190)));
        f.go(2);
        for _ in 0..200 {
            f.edit(|e| e.insert("ы"));
        }
        let len = f.letter().len();
        assert!((LETTER - 12..=LETTER).contains(&len), "{len}");
        // There is always room to take something out.
        assert!(f.edit(|e| e.backspace(false)));
    }
}
