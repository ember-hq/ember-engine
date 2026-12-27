//! Counting what the program asks the allocator for (v0.5 Q11, ADR-131).
//!
//! `ember-editor`'s binary installs [`Counting`] as its allocator: the
//! system's, with three counters in front. `ember-editor perf` reads them
//! round each frame's work, so a case says how many allocations a frame
//! makes and how many bytes they ask for, and after it, for the bytes
//! the program holds ([`live`]). A program that did not install it (a
//! test, a game's own editor) reads `None`.
//!
//! What is counted: every allocation made through Rust's allocator, on
//! any thread, the Luau VM's included (mlua allocates through it). What
//! is not: memory C code takes with `malloc` itself (the GL driver, the
//! window). A `realloc` counts as one allocation of the new size.
//!
//! The cost is two relaxed atomic additions an allocation and one a
//! free, a few per cent of the allocation itself; the players do not
//! carry it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNT: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
/// Bytes given back. `BYTES - FREED` is what the program holds.
static FREED: AtomicU64 = AtomicU64::new(0);

/// The system allocator, counting. Install it in a binary:
///
/// ```ignore
/// #[global_allocator]
/// static ALLOCATOR: ember_editor::alloc_count::Counting = ember_editor::alloc_count::Counting;
/// ```
pub struct Counting;

fn count(bytes: usize) {
    COUNT.fetch_add(1, Ordering::Relaxed);
    BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
}

// SAFETY: every method hands the same layout and pointer on to `System`,
// which upholds `GlobalAlloc`'s contract; the counters touch no memory
// the caller owns and never allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller's layout, passed on unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller's layout, passed on unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        FREED.fetch_add(layout.size() as u64, Ordering::Relaxed);
        // SAFETY: `ptr` came from this allocator, which is `System`,
        // with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        FREED.fetch_add(layout.size() as u64, Ordering::Relaxed);
        // SAFETY: `ptr` came from `System` with `layout`; the caller
        // vouches for `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Allocations made and bytes asked for since the program started, or
/// `None` when [`Counting`] is not this program's allocator.
pub fn counts() -> Option<(u64, u64)> {
    let count = COUNT.load(Ordering::Relaxed);
    // Any Rust program has allocated long before it can ask.
    (count > 0).then(|| (count, BYTES.load(Ordering::Relaxed)))
}

/// The bytes the program holds now through Rust's allocator (asked for
/// and not given back), or `None` when [`Counting`] is not installed.
/// What an allocation rounds up to, and what the allocator keeps for
/// itself, are not in it: the process's memory is larger.
pub fn live() -> Option<u64> {
    let (_, bytes) = counts()?;
    Some(bytes.saturating_sub(FREED.load(Ordering::Relaxed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_what_goes_through_it() {
        let layout = Layout::from_size_align(64, 8).unwrap();
        let (before_n, before_b) = (COUNT.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed));
        let before_f = FREED.load(Ordering::Relaxed);
        // SAFETY: a non-zero layout; the pointer is checked, grown with
        // the layout it was made with and freed with the new size.
        unsafe {
            let p = Counting.alloc(layout);
            assert!(!p.is_null());
            let p = Counting.realloc(p, layout, 128);
            assert!(!p.is_null());
            Counting.dealloc(p, Layout::from_size_align(128, 8).unwrap());
        }
        // Other tests may run beside this one, but none through
        // `Counting`: the test binary's allocator is the system's.
        assert_eq!(COUNT.load(Ordering::Relaxed) - before_n, 2);
        assert_eq!(BYTES.load(Ordering::Relaxed) - before_b, 64 + 128);
        // All of it given back: the 64 at the `realloc`, the 128 after.
        assert_eq!(FREED.load(Ordering::Relaxed) - before_f, 64 + 128);
        assert!(live().is_some());
        assert!(counts().is_some());
    }
}
