//! What Orchard does while the whole computer is short of memory: it waits.
//!
//! A game that takes all there is makes every other program fail for a moment. Rust ends a program at once then, and the
//! user is left without a Dock. Windows enlarges its page file within a second or two, so a request is repeated.

use std::alloc::{GlobalAlloc, Layout, System};
use std::time::Duration;

/// How long is waited for memory, and how often it is asked for.
const TRIES: u32 = 800;
const PAUSE: Duration = Duration::from_millis(25);
/// Nothing in Orchard needs that much at once: such a request is a mistake, and waiting would only hide it.
const ABSURD: usize = 1 << 30;

pub struct Patient;

fn patiently(size: usize, pause: Duration, ask: impl Fn() -> *mut u8) -> *mut u8 {
    let first = ask();
    if !first.is_null() || size >= ABSURD { first } else { again(pause, ask) }
}

#[cold]
fn again(pause: Duration, ask: impl Fn() -> *mut u8) -> *mut u8 {
    for _ in 0..TRIES {
        std::thread::sleep(pause);
        let p = ask();
        if !p.is_null() {
            return p;
        }
    }
    std::ptr::null_mut()
}

// SAFETY: everything is passed on to the allocator of the system as it came. One that fails has changed nothing, so it
// may be asked again.
unsafe impl GlobalAlloc for Patient {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        patiently(l.size(), PAUSE, || unsafe { System.alloc(l) })
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        patiently(l.size(), PAUSE, || unsafe { System.alloc_zeroed(l) })
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        patiently(size, PAUSE, || unsafe { System.realloc(p, l, size) })
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn memory_that_comes_later_is_good_enough() {
        let (asked, mut byte) = (Cell::new(0), 0u8);
        let p: *mut u8 = &mut byte;
        let after = |n: u32| {
            asked.set(0);
            patiently(100, Duration::ZERO, || {
                asked.set(asked.get() + 1);
                if asked.get() > n { p } else { std::ptr::null_mut() }
            })
        };
        assert_eq!((after(0), asked.get()), (p, 1));
        assert_eq!((after(5), asked.get()), (p, 6));
        assert!(after(TRIES + 1).is_null(), "not for ever");
        assert!(patiently(ABSURD, Duration::from_secs(60), std::ptr::null_mut).is_null(), "a mistake shows at once");
    }
}
