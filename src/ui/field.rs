//! One line of text that is being written: its letters, the caret and what is selected.

/// Places in the text are counted in bytes and always lie between two letters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    text: String,
    caret: usize,
    /// The other end of the selection; where the caret is when nothing is selected.
    anchor: usize,
    /// There was no room for all of what was written last.
    cut: bool,
}

/// More than this is not taken: nobody searches for a whole book that was on the clipboard.
const MOST: usize = 200;

impl Field {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Both ends of what is selected, the first one first.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn selected(&self) -> &str {
        let (a, b) = self.selection();
        &self.text[a..b]
    }

    /// Whether what is written next goes to the end of the text.
    pub fn at_end(&self) -> bool {
        self.caret == self.text.len() && self.anchor == self.caret
    }

    pub fn set(&mut self, text: &str) {
        self.text.clear();
        (self.caret, self.anchor) = (0, 0);
        self.insert(text);
    }

    /// Writes over what is selected. Line breaks turn into spaces.
    pub fn insert(&mut self, new: &str) {
        let (a, b) = self.selection();
        let room = MOST.saturating_sub(self.text.chars().count() - self.selected().chars().count());
        let new = new.trim_matches(['\r', '\n']).replace("\r\n", " ");
        let mut letters = new.chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).filter(|c| !c.is_control());
        let new: String = letters.by_ref().take(room).collect();
        self.cut = letters.next().is_some();
        self.text.replace_range(a..b, &new);
        self.caret = a + new.len();
        self.anchor = self.caret;
    }

    /// Whether a part is missing of what was written last.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    /// Everything is as it was `before`, except that this is remembered.
    pub fn refuse(&mut self, before: Field) {
        *self = Field { cut: true, ..before };
    }

    /// Puts the caret somewhere; with `select` the other end of the selection stays.
    pub fn put(&mut self, at: usize, select: bool) {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        (self.caret, self.cut) = (at, false);
        if !select {
            self.anchor = at;
        }
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret, self.cut) = (0, self.text.len(), false);
    }

    /// The place one letter to the left of the caret, or one word.
    fn before(&self, word: bool) -> usize {
        let left = &self.text[..self.caret];
        if word {
            let word = left.trim_end_matches(|c: char| !c.is_alphanumeric());
            return word.trim_end_matches(char::is_alphanumeric).len();
        }
        left.char_indices().next_back().map_or(0, |c| c.0)
    }

    fn after(&self, word: bool) -> usize {
        let right = &self.text[self.caret..];
        let rest = if word {
            right.trim_start_matches(char::is_alphanumeric).trim_start_matches(|c: char| !c.is_alphanumeric()).len()
        } else {
            right.chars().next().map_or(0, |c| right.len() - c.len_utf8())
        };
        self.text.len() - rest
    }

    pub fn left(&mut self, word: bool, select: bool) {
        // Without Shift a selection only collapses to its end on that side.
        let (a, b) = self.selection();
        let to = if a != b && !select && !word { a } else { self.before(word) };
        self.put(to, select);
    }

    pub fn right(&mut self, word: bool, select: bool) {
        let (a, b) = self.selection();
        let to = if a != b && !select && !word { b } else { self.after(word) };
        self.put(to, select);
    }

    /// Removes what is selected, else what is before the caret.
    pub fn backspace(&mut self, word: bool) {
        if self.caret == self.anchor {
            self.anchor = self.before(word);
        }
        self.insert("");
    }

    pub fn delete(&mut self, word: bool) {
        if self.caret == self.anchor {
            self.anchor = self.after(word);
        }
        self.insert("");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str) -> Field {
        let mut f = Field::default();
        f.set(text);
        f
    }

    #[test]
    fn letters_go_where_the_caret_is() {
        let mut f = field("прет");
        f.left(false, false);
        f.left(false, false);
        f.insert("ив");
        assert_eq!((f.text(), f.caret()), ("привет", "прив".len()));
        f.put(3, false);
        assert_eq!(f.caret(), 2, "never in the middle of a letter");
        f.insert("два\r\nстроки\n");
        assert_eq!(f.text(), "пдва строкиривет");
    }

    #[test]
    fn the_caret_walks_over_letters_and_words() {
        let mut f = field("Visual Studio  код");
        f.left(true, false);
        assert_eq!(f.caret(), "Visual Studio  ".len());
        f.left(true, false);
        assert_eq!(f.caret(), "Visual ".len());
        f.right(true, false);
        assert_eq!(f.caret(), "Visual Studio  ".len());
        f.right(true, false);
        f.right(false, false);
        assert!(f.at_end());
        f.put(0, false);
        f.left(true, false);
        assert_eq!(f.caret(), 0);
    }

    #[test]
    fn a_selection_is_written_over_and_collapses() {
        let mut f = field("один два");
        f.left(true, true);
        assert_eq!(f.selected(), "два");
        assert!(!f.at_end());
        f.insert("три");
        assert_eq!(f.text(), "один три");
        f.select_all();
        f.left(false, false);
        assert_eq!((f.caret(), f.selected()), (0, ""));
        f.select_all();
        f.insert("");
        assert!(f.is_empty());
    }

    #[test]
    fn deleting_takes_letters_words_or_the_selection() {
        let mut f = field("один два три");
        f.backspace(false);
        assert_eq!(f.text(), "один два тр");
        f.backspace(true);
        assert_eq!(f.text(), "один два ");
        f.put(0, false);
        f.delete(true);
        assert_eq!(f.text(), "два ");
        f.delete(false);
        assert_eq!(f.text(), "ва ");
        f.select_all();
        f.backspace(false);
        f.backspace(true);
        f.delete(true);
        assert_eq!(f.text(), "");
    }

    #[test]
    fn it_does_not_take_a_book() {
        assert_eq!(field(&"ы".repeat(5000)).text().chars().count(), MOST);
    }
}
