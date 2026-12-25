//! Large allocations come straight from the system and return to it when freed. The daemon
//! reads megabytes of transcript to keep a few lines, and macOS's allocator on Apple silicon
//! holds on to every large block it has once given out, whatever it is asked to release.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};

/// From here on a block has pages of its own. Below, mapping would cost more than it saves.
const LARGE: usize = 64 * 1024;

pub struct Returning;

fn page() -> usize {
    static PAGE: AtomicUsize = AtomicUsize::new(0);
    let known = PAGE.load(Ordering::Relaxed);
    if known != 0 {
        return known;
    }
    // SAFETY: `sysconf` has no preconditions and does not allocate.
    let size = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(LARGE);
    PAGE.store(size, Ordering::Relaxed);
    size
}

/// The length of the pages for `size` bytes, or 0 where there are none so large.
fn mapped(size: usize) -> usize {
    size.checked_next_multiple_of(page()).unwrap_or(0)
}

fn is_large(layout: Layout) -> bool {
    layout.size() >= LARGE && layout.align() <= page()
}

fn map(size: usize) -> *mut u8 {
    // SAFETY: a new private mapping touches no other memory; a length of 0 fails.
    let at = unsafe {
        libc::mmap(
            null_mut(),
            mapped(size),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    if at == libc::MAP_FAILED { null_mut() } else { at.cast() }
}

/// # Safety
/// The `len` bytes at `at` are whole pages of a mapping made by `map` that nobody uses.
unsafe fn unmap(at: *mut u8, len: usize) {
    if len > 0 {
        // SAFETY: as the caller promises.
        unsafe { libc::munmap(at.cast(), len) };
    }
}

// SAFETY: which of the two a block came from follows from its layout alone, which every
// later call repeats. Mappings are page-aligned, zeroed and at least as long as asked.
unsafe impl GlobalAlloc for Returning {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_large(layout) {
            return map(layout.size());
        }
        // SAFETY: the caller's promises are those `System` asks for, here and below.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_large(layout) {
            return map(layout.size());
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if is_large(layout) {
            return unsafe { unmap(at, mapped(layout.size())) };
        }
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller promises a valid size for this alignment.
        let new = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        if !is_large(layout) && !is_large(new) {
            return unsafe { System.realloc(at, layout, size) };
        }
        let (had, needs) = (mapped(layout.size()), mapped(size));
        if is_large(layout) && is_large(new) && needs != 0 && needs <= had {
            // SAFETY: what is behind the new length is no longer used.
            unsafe { unmap(at.add(needs), had - needs) };
            return at;
        }
        // SAFETY: both blocks are valid for the smaller of the sizes and do not overlap.
        unsafe {
            let moved = self.alloc(new);
            if !moved.is_null() {
                copy_nonoverlapping(at, moved, layout.size().min(size));
                self.dealloc(at, layout);
            }
            moved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_keeps_its_bytes_through_every_change_of_size() {
        let sizes = [
            10,
            LARGE - 1,
            LARGE,
            LARGE + 1,
            5 * LARGE,
            5 * LARGE - 9,
            LARGE,
            100,
            3 * LARGE,
        ];
        let byte = |i: usize| (i % 251) as u8;
        let mut layout = Layout::from_size_align(1, 1).unwrap();
        // SAFETY: each layout is the one its block was last given.
        unsafe {
            let mut at = Returning.alloc(layout);
            at.write(byte(0));
            for size in sizes {
                at = Returning.realloc(at, layout, size);
                let kept = std::slice::from_raw_parts(at, layout.size().min(size));
                assert!(kept.iter().enumerate().all(|(i, b)| *b == byte(i)), "{size}");
                (0..size).for_each(|i| at.add(i).write(byte(i)));
                layout = Layout::from_size_align(size, 1).unwrap();
            }
            Returning.dealloc(at, layout);
        }
    }

    #[test]
    fn a_large_block_is_zeroed_and_aligned_and_shrinks_in_place() {
        let layout = Layout::from_size_align(64 * LARGE, 4096).unwrap();
        // SAFETY: the block is freed once, with its own layout, and not read afterwards.
        unsafe {
            let at = Returning.alloc_zeroed(layout);
            assert_eq!(at as usize % 4096, 0);
            assert!((0..layout.size()).all(|i| *at.add(i) == 0));
            let half = Returning.realloc(at, layout, 32 * LARGE);
            assert_eq!(half, at);
            let layout = Layout::from_size_align(32 * LARGE, 4096).unwrap();
            Returning.dealloc(half, layout);
        }
        let too_large = Layout::from_size_align(isize::MAX as usize - 4096, 1).unwrap();
        // SAFETY: nothing is allocated.
        assert!(unsafe { Returning.alloc(too_large) }.is_null());
    }
}
