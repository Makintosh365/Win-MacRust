//! What matches what is typed, how well, and what a sum comes to. Nothing here asks Windows for anything.

/// The keys of an English and of a Russian keyboard, in the same order.
const LATIN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,./~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>?";
const RUSSIAN: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю.ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ,";

/// What the same keys would have written with the other keyboard layout: "ghbdtn" is "привет".
pub fn other_layout(text: &str) -> String {
    let russian = text.chars().any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'));
    let (from, to) = if russian { (RUSSIAN, LATIN) } else { (LATIN, RUSSIAN) };
    text.chars().map(|c| from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i)).unwrap_or(c)).collect()
}

/// Small letters, and "е" for "ё": nobody types the dots.
pub fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).map(|c| if c == 'ё' { 'е' } else { c }).collect()
}

/// A name that is looked through again and again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    text: String,
    /// Where its words begin. "PowerPoint 2024" has three.
    starts: Vec<usize>,
}

impl Name {
    pub fn new(name: &str) -> Name {
        let (mut text, mut starts) = (String::new(), Vec::new());
        let mut before = ' ';
        for c in name.chars() {
            let hump = before.is_lowercase() && c.is_uppercase() || before.is_numeric() != c.is_numeric();
            if c.is_alphanumeric() && (!before.is_alphanumeric() || hump) {
                starts.push(text.len());
            }
            text += &fold(c.encode_utf8(&mut [0; 4]));
            before = c;
        }
        Name { text, starts }
    }

    /// How well some words fit: 4 it is the name, 3 it starts with them, 2 each begins a word of it, or they are its
    /// first letters, 1 they are somewhere in it.
    fn fit(&self, words: &[String]) -> u8 {
        let whole = words.join(" ");
        if whole.is_empty() {
            return 0;
        }
        if self.text == whole {
            return 4;
        }
        if self.text.starts_with(&whole) {
            return 3;
        }
        let begins = |w: &String| self.starts.iter().any(|s| self.text[*s..].starts_with(w.as_str()));
        if words.iter().all(begins) {
            return 2;
        }
        let first: String = self.starts.iter().filter_map(|s| self.text[*s..].chars().next()).collect();
        if words.len() == 1 && whole.chars().count() > 1 && first.starts_with(&whole) {
            return 2;
        }
        words.iter().all(|w| self.text.contains(w.as_str())) as u8
    }
}

/// What was typed, as it is and as it would be with the other keyboard layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    words: Vec<String>,
    swapped: Vec<String>,
}

impl Query {
    pub fn new(text: &str) -> Query {
        let words = |s: &str| s.split_whitespace().map(fold).collect();
        Query { words: words(text), swapped: words(&other_layout(text)) }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn words(&self) -> &[String] {
        &self.words
    }

    pub fn swapped(&self) -> &[String] {
        &self.swapped
    }

    /// How well a name fits, from 1 to 8; `None` if it does not. Of two equal ones the one that was meant as it was
    /// typed is better.
    pub fn fit(&self, name: &Name) -> Option<u8> {
        let (direct, other) = (name.fit(&self.words) * 2, (name.fit(&self.swapped) * 2).saturating_sub(1));
        Some(direct.max(other)).filter(|f| *f > 0)
    }
}

/// From here on the beginning of a word was found, and not only something in the middle of one.
pub const WORD: u8 = 3;

/// The result of "12*3,5"; `None` when it is no sum. A lone number is none either.
pub fn sum(text: &str) -> Option<f64> {
    let c: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !c.iter().any(char::is_ascii_digit) || !c.iter().skip(1).any(|c| "+-−–*×·/÷:^%".contains(*c)) {
        return None;
    }
    let mut p = Parser { c, at: 0, depth: 0 };
    let v = p.terms()?;
    (p.at == p.c.len() && v.is_finite()).then_some(v)
}

struct Parser {
    c: Vec<char>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn next_in(&mut self, set: &str) -> Option<char> {
        let c = self.c.get(self.at).copied().filter(|c| set.contains(*c))?;
        self.at += 1;
        Some(c)
    }

    fn terms(&mut self) -> Option<f64> {
        let mut v = self.factors()?;
        while let Some(sign) = self.next_in("+-−–") {
            let from = self.at;
            let mut w = self.factors()?;
            // "200+10%" is 220: a share of what is before it.
            let share = self.at > from && self.c[self.at - 1] == '%' && self.c[from..self.at - 1].iter().all(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
            if share {
                w *= v;
            }
            v += if sign == '+' { w } else { -w };
        }
        Some(v)
    }

    fn factors(&mut self) -> Option<f64> {
        let mut v = self.signed()?;
        while let Some(sign) = self.next_in("*×·/÷:") {
            let w = self.signed()?;
            v = if "*×·".contains(sign) { v * w } else { v / w };
        }
        Some(v)
    }

    fn signed(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let v = match self.next_in("+-−–") {
            Some('+') => self.signed()?,
            Some(_) => -self.signed()?,
            None => self.power()?,
        };
        self.depth -= 1;
        Some(v)
    }

    fn power(&mut self) -> Option<f64> {
        let mut v = self.number()?;
        while self.next_in("%").is_some() {
            v /= 100.0;
        }
        if self.next_in("^").is_some() {
            v = v.powf(self.signed()?);
        }
        Some(v)
    }

    fn number(&mut self) -> Option<f64> {
        if self.next_in("(").is_some() {
            let v = self.terms()?;
            self.next_in(")")?;
            return Some(v);
        }
        let from = self.at;
        while self.c.get(self.at).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
            self.at += 1;
        }
        self.c[from..self.at].iter().map(|c| if *c == ',' { '.' } else { *c }).collect::<String>().parse().ok()
    }
}

/// A number as one would write it, with at most ten digits after the comma.
pub fn number(v: f64, comma: bool) -> String {
    if v != 0.0 && !(1e-9..1e15).contains(&v.abs()) {
        let s = format!("{v:.6e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        return format!("{m}e{e}").replace('.', if comma { "," } else { "." });
    }
    // A double holds about 15 digits: more of them would only show its error.
    let whole = v.abs().max(1.0).log10() as usize + 1;
    let s = format!("{v:.*}", 10.min(15usize.saturating_sub(whole)));
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    let s = if s == "-0" { "0" } else { s };
    s.replace('.', if comma { "," } else { "." })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(text: &str, name: &str) -> u8 {
        Query::new(text).fit(&Name::new(name)).unwrap_or(0)
    }

    #[test]
    fn the_beginning_of_a_word_beats_its_middle() {
        assert!(fit("notepad", "Notepad") > fit("note", "Notepad"));
        assert!(fit("note", "Notepad") > fit("note", "My notes"));
        assert!(fit("note", "My notes") > fit("note", "Keynote"));
        assert!(fit("note", "My notes") >= WORD && fit("note", "Keynote") < WORD);
        assert_eq!(fit("note", "Calculator"), 0);
        assert_eq!(fit("", "Calculator"), 0);
        assert_eq!(fit("  ", "Calculator"), 0);
    }

    #[test]
    fn words_may_come_in_any_order_and_as_first_letters() {
        assert!(fit("код visual", "Visual Studio Код") >= WORD);
        assert!(fit("point", "PowerPoint 2024") >= WORD);
        assert!(fit("24", "Photoshop24") >= WORD);
        assert!(fit("vsc", "Visual Studio Code") >= WORD);
        assert_eq!(fit("visual word", "Visual Studio Code"), 0);
    }

    #[test]
    fn case_and_the_dots_of_yo_do_not_matter() {
        assert_eq!(fit("ЕЖЕДНЕВНИК", "Ежедневник"), 8);
        assert_eq!(fit("елка", "Ёлка"), 8);
        assert_eq!(fit("ёлка", "елка"), 8);
    }

    #[test]
    fn the_wrong_keyboard_layout_is_understood() {
        assert_eq!(other_layout("ghbdtn"), "привет");
        assert_eq!(other_layout("руддщ"), "hello");
        assert_eq!(other_layout("Ye;yj 5"), "Нужно 5");
        let there_and_back = other_layout(&other_layout("[hjv"));
        assert_eq!(there_and_back, "[hjv");
        assert!(fit("ghbdtn", "Привет") >= WORD && fit("сршкщ", "Chiro") > 0);
        assert!(fit("ghb", "ghb") > fit("ghb", "при"), "what was typed comes first");
        // A beginning in the other layout is still better than a middle as it was typed.
        assert!(fit("ghb", "Привет") > fit("ghb", "xghb"));
        assert_eq!(LATIN.chars().count(), RUSSIAN.chars().count());
    }

    #[test]
    fn sums_come_out_right() {
        let is = |s: &str, v: f64| assert!((sum(s).unwrap_or(f64::NAN) - v).abs() < 1e-9, "{s}: {:?}", sum(s));
        is("12*3,5", 42.0);
        is("2+2*2", 6.0);
        is("(2+2)*2", 8.0);
        is("-3 - -4", 1.0);
        is("2^3^2", 512.0);
        is("-2^2", -4.0);
        is("10/4", 2.5);
        is("7 × 6 ÷ 2", 21.0);
        is("200+10%", 220.0);
        is("50%*8", 4.0);
        is(".5+1", 1.5);
        for s in ["", "12", "3.14", "a+b", "2+", "(2+2", "2+2)", "1/0", "1..2+1", "-", "%", "2 apples + 3", "+7", "8-800-x"] {
            assert_eq!(sum(s), None, "{s}");
        }
        assert_eq!(sum(&"(".repeat(100_000)), None, "no stack is that deep");
        assert_eq!(sum(&("1+".to_string() + &"(".repeat(100_000))), None);
        assert_eq!(sum(&("1".to_string() + &"-".repeat(100_000))), None);
    }

    #[test]
    fn numbers_are_written_without_noise() {
        assert_eq!(number(42.0, true), "42");
        assert_eq!(number(0.1 + 0.2, true), "0,3");
        assert_eq!(number(2.5, false), "2.5");
        assert_eq!(number(-0.0, true), "0");
        assert_eq!(number(1.0 / 3.0, false), "0.3333333333");
        assert_eq!(number(123456789012.0 * 1000.0, false), "123456789012000");
        assert_eq!(number(1200.0, false), "1200");
        assert_eq!(number(2e20, true), "2e20");
        assert_eq!(number(1.5e-12, true), "1,5e-12");
    }
}
