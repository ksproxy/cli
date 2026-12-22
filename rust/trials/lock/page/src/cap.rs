//! The most memory that the program may take from its heap: more than that ends it, as --max-old-space-size does.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Cap;
static USED: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn limit(bytes: usize) {
    MOST.store(bytes, Relaxed);
}

// SAFETY: every call goes to the system's allocator with the arguments it came with. A null answer is allowed.
unsafe impl GlobalAlloc for Cap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if USED.fetch_add(layout.size(), Relaxed) + layout.size() > MOST.load(Relaxed) {
            USED.fetch_sub(layout.size(), Relaxed);
            return std::ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}
