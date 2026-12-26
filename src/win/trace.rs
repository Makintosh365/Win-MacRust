//! How long things took, so that a stutter can be looked into after it was seen. The last minutes are kept; they are
//! written down with the picture of the Dock (`WM_PICTURE`).

use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

/// When it was over in milliseconds from the start, what it was, and how many milliseconds it took.
pub type Note = (f32, &'static str, f32);

const KEPT: usize = 6000;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static NOTES: Mutex<VecDeque<Note>> = Mutex::new(VecDeque::new());

pub fn note(what: &'static str, since: Instant) {
    let start = *START;
    let mut all = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    if all.len() == KEPT {
        all.pop_front();
    }
    all.push_back((start.elapsed().as_secs_f32() * 1000.0, what, since.elapsed().as_secs_f32() * 1000.0));
}

pub fn take() -> Vec<Note> {
    NOTES.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect()
}

/// For everything that was noted: how often, half and 95 of 100 within how many milliseconds, and the longest.
pub fn summary(all: &[Note]) -> String {
    let mut kinds: Vec<&'static str> = all.iter().map(|n| n.1).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let mut out = String::new();
    for kind in kinds {
        let mut t: Vec<f32> = all.iter().filter(|n| n.1 == kind).map(|n| n.2).collect();
        t.sort_by(f32::total_cmp);
        out += &format!("{kind:<28} {:>5} times, half within {:>6.1} ms, 95 of 100 within {:>6.1}, longest {:>6.1}\n", t.len(), t[t.len() / 2], t[t.len() * 95 / 100], t[t.len() - 1]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_long_things_took() {
        let all = [(1.0, "a", 5.0), (2.0, "b", 1.0), (3.0, "a", 9.0)];
        let s = summary(&all);
        assert_eq!(s.lines().count(), 2);
        assert!(s.starts_with("a ") && s.contains("2 times") && s.contains("longest    9.0"), "{s}");
    }
}
