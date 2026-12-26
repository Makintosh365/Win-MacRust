//! One line of text that is being typed: a new name, or what to look for.

/// Every how many seconds the caret goes and comes back.
const BEAT: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    letters: Vec<char>,
    caret: usize,
    /// The other end of the selection.
    mark: usize,
    /// Seconds since the caret last moved.
    calm: f32,
}

impl Field {
    /// With the first `chosen` bytes of the text selected.
    pub fn new(text: &str, chosen: usize) -> Field {
        Field { letters: text.chars().collect(), caret: text.get(..chosen).unwrap_or(text).chars().count(), mark: 0, calm: 0.0 }
    }

    pub fn text(&self) -> String {
        self.letters.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.letters.is_empty()
    }

    /// The text before the selection, in it and after it.
    pub fn parts(&self) -> (String, String, String) {
        let (a, b) = self.range();
        let s = |r: &[char]| r.iter().collect();
        (s(&self.letters[..a]), s(&self.letters[a..b]), s(&self.letters[b..]))
    }

    pub fn before_caret(&self) -> String {
        self.letters[..self.caret].iter().collect()
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.mark
    }

    fn range(&self) -> (usize, usize) {
        (self.caret.min(self.mark), self.caret.max(self.mark))
    }

    fn put(&mut self, at: usize, extend: bool) {
        self.caret = at.min(self.letters.len());
        if !extend {
            self.mark = self.caret;
        }
        self.calm = 0.0;
    }

    pub fn insert(&mut self, text: &str) {
        let (a, b) = self.range();
        let new: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        let end = a + new.len();
        self.letters.splice(a..b, new);
        self.put(end, false);
    }

    /// Removes the selection, or the letter before or after the caret.
    pub fn erase(&mut self, forward: bool) {
        if !self.has_selection() {
            self.go(if forward { Step::Right } else { Step::Left }, true);
        }
        self.insert("");
    }

    pub fn go(&mut self, step: Step, extend: bool) {
        let (a, b) = self.range();
        let word = |c: char| c.is_alphanumeric();
        let at = match step {
            Step::Left if self.has_selection() && !extend => a,
            Step::Right if self.has_selection() && !extend => b,
            Step::Left => self.caret.saturating_sub(1),
            Step::Right => self.caret + 1,
            Step::Start => 0,
            Step::End => self.letters.len(),
            Step::WordLeft => {
                let before = &self.letters[..self.caret];
                let end = before.iter().rposition(|c| word(*c)).map_or(0, |i| i + 1);
                before[..end].iter().rposition(|c| !word(*c)).map_or(0, |i| i + 1)
            }
            Step::WordRight => {
                let after = &self.letters[self.caret..];
                let start = after.iter().position(|c| word(*c)).unwrap_or(after.len());
                self.caret + start + after[start..].iter().position(|c| !word(*c)).unwrap_or(after.len() - start)
            }
        };
        self.put(at, extend);
    }

    pub fn select_all(&mut self) {
        (self.mark, self.caret, self.calm) = (0, self.letters.len(), 0.0);
    }

    /// Puts the caret where the pointer is; `width` tells how wide a beginning of the text is.
    pub fn point(&mut self, x: f32, extend: bool, mut width: impl FnMut(&str) -> f32) {
        let mut at = 0;
        let mut text = String::new();
        let mut last = 0.0;
        for c in &self.letters {
            text.push(*c);
            let w = width(&text);
            if x < (last + w) * 0.5 {
                break;
            }
            (last, at) = (w, at + 1);
        }
        self.put(at, extend);
    }

    /// Moves the caret on. Returns whether it looks different now: that is not to be seen in every frame.
    pub fn step(&mut self, dt: f32) -> bool {
        let shade = |f: &Field| (f.caret_light() * 10.0).round();
        let before = shade(self);
        self.calm = (self.calm + dt) % (BEAT * 60.0);
        shade(self) != before && !self.has_selection()
    }

    /// For how many seconds the caret will stay as it is. With something selected there is none.
    pub fn rests(&self) -> f32 {
        if self.has_selection() {
            return BEAT;
        }
        let t = (self.calm / BEAT).fract();
        BEAT * if t < 0.45 { 0.45 - t } else if (0.65..0.8).contains(&t) { 0.8 - t } else { 0.0 }
    }

    /// How dark the caret is. The proportions are those of scene 233: it fades within a fifth of the time, is away for
    /// a sixth, comes back within a fifth and stays for the rest.
    pub fn caret_light(&self) -> f32 {
        let t = (self.calm / BEAT).fract();
        let ramp = |from: f32| ((t - from) / 0.2).clamp(0.0, 1.0);
        1.0 - ramp(0.45) + ramp(0.8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::finder::entry::stem_len;

    #[test]
    fn renaming_starts_with_the_name_and_not_its_ending() {
        // Scenes 229 and 230: "draft" is selected, ".txt" is not; "select all" takes both.
        let mut f = Field::new("draft.txt", stem_len("draft.txt"));
        assert_eq!(f.parts(), (String::new(), "draft".into(), ".txt".into()));
        f.select_all();
        assert_eq!(f.parts().1, "draft.txt");
        f.insert("final.txt");
        assert_eq!((f.text().as_str(), f.has_selection()), ("final.txt", false));
    }

    #[test]
    fn the_caret_walks_by_letters_and_by_words() {
        let mut f = Field::new("Отчёт за май.docx", 0);
        f.go(Step::WordRight, false);
        assert_eq!(f.before_caret(), "Отчёт");
        f.go(Step::WordRight, true);
        assert_eq!(f.parts().1, " за");
        f.go(Step::Left, false);
        f.erase(false);
        assert_eq!(f.text(), "Отчё за май.docx");
        f.go(Step::End, false);
        f.go(Step::WordLeft, false);
        f.erase(true);
        assert_eq!(f.text(), "Отчё за май.ocx");
        f.go(Step::Start, false);
        f.erase(false);
        assert_eq!(f.text(), "Отчё за май.ocx", "nothing before the first letter");
    }

    #[test]
    fn a_click_puts_the_caret_between_letters() {
        let mut f = Field::new("abcdef", 0);
        f.point(26.0, false, |s| s.len() as f32 * 10.0);
        assert_eq!(f.before_caret(), "abc");
        f.point(999.0, true, |s| s.len() as f32 * 10.0);
        assert_eq!(f.parts().1, "def");
    }

    #[test]
    fn a_caret_that_stands_still_says_for_how_long() {
        let mut f = Field::new("a", 1);
        assert!(f.rests() == BEAT && !f.step(0.6), "all of it is selected");
        f.go(Step::End, false);
        let (mut time, mut changes) = (0.0, 0);
        while time < 10.0 {
            // Exactly for as long as it says nothing happens, however late somebody looks again.
            let nap = f.rests();
            assert!(!f.step(nap), "at {time}");
            changes += f.step(1.0 / 144.0) as i32;
            time += nap + 1.0 / 144.0;
        }
        assert!((190..=202).contains(&changes), "{changes}: ten steps each way");
    }

    #[test]
    fn the_caret_fades_as_on_the_recording() {
        // Scene 233: frames of one beat of fifteen, and how dark the caret was (red of 43 is all, 209 is none).
        let seen = [(0, 1.0), (1, 0.69), (2, 0.39), (3, 0.0), (5, 0.0), (6, 0.25), (7, 0.5), (8, 1.0), (14, 1.0)];
        for (frame, dark) in seen {
            // The fade begins at the first of these frames.
            let f = Field { calm: BEAT * (0.45 + frame as f32 / 15.0), ..Field::default() };
            assert!((f.caret_light() - dark).abs() < 0.1, "{frame}: {} and not {dark}", f.caret_light());
        }
    }
}
