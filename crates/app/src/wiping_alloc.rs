//! A global allocator that wipes every block before freeing it.
//!
//! Our own buffers are zeroized, but dependencies make copies we cannot reach: SCTK, for one,
//! clones and drops the text of each key press.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    ptr, slice,
};

use zeroize::Zeroize;

#[global_allocator]
static ALLOCATOR: Wiping<System> = Wiping(System);

struct Wiping<A>(A);

// SAFETY: forwards to the inner allocator, which upholds the contract. Blocks are only written to
// while they are still owned by the caller.
unsafe impl<A: GlobalAlloc> GlobalAlloc for Wiping<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { self.0.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { self.0.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        unsafe {
            // Bytes the owner never wrote are uninitialised, hence the plain volatile writes of
            // `zeroize` through `MaybeUninit`.
            slice::from_raw_parts_mut(block.cast::<std::mem::MaybeUninit<u8>>(), layout.size())
                .zeroize();
            self.0.dealloc(block, layout);
        }
    }

    /// Never grows in place through the system, which could move the block and free the old one
    /// unwiped.
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        unsafe {
            let new = self.alloc(Layout::from_size_align_unchecked(new_size, layout.align()));
            if !new.is_null() {
                ptr::copy_nonoverlapping(block, new, layout.size().min(new_size));
                self.dealloc(block, layout);
            }
            new
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Checks that blocks arrive wiped.
    struct Checking(AtomicUsize);

    unsafe impl GlobalAlloc for Checking {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
            unsafe {
                assert!((0..layout.size()).all(|i| *block.add(i) == 0));
                System.dealloc(block, layout);
            }
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn wipes_on_free_and_realloc() {
        let allocator = Wiping(Checking(AtomicUsize::new(0)));
        let layout = Layout::from_size_align(7, 1).unwrap();
        // SAFETY: every access stays inside the current block.
        unsafe {
            let block = allocator.alloc(layout);
            ptr::copy_nonoverlapping(b"hunter2".as_ptr(), block, 7);
            let block = allocator.realloc(block, layout, 64);
            assert_eq!(slice::from_raw_parts(block, 7), b"hunter2");
            ptr::write_bytes(block, b'x', 64);
            allocator.dealloc(block, Layout::from_size_align(64, 1).unwrap());
        }
        assert_eq!(allocator.0.0.load(Ordering::Relaxed), 2);
    }
}
