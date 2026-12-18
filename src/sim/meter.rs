//! [`HeapMeter`]: how much heap an app takes, for a test that it fits the board's.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// A global allocator that counts the bytes in use, for a test that the app fits the board's heap,
/// [`HEAP_SIZE`](crate::HEAP_SIZE) bytes. It allocates with the system's allocator, and its
/// [`peak`](Self::peak) measures the most bytes in use at once while a closure runs: the app built
/// and played in a [`Sim`](super::Sim), say.
///
/// It counts every allocation of the test program, on every thread: give it a test file of its
/// own, with that test only.
///
/// It measures the desktop's build of the app, whose pointers take 8 bytes, not the board's 4: a
/// `Vec` or a `String` takes 24 bytes, not 12. The count is then above the board's, which leaves
/// room for what it misses: the losses of the board's allocator to fragmentation. A reallocation
/// counts the old and the new block for a moment, as on the board, whose allocator copies too.
///
/// ```no_run
/// use mseq_rt::HEAP_SIZE;
/// use mseq_rt::sim::HeapMeter;
///
/// #[global_allocator]
/// static HEAP: HeapMeter = HeapMeter::new();
///
/// let (_, used) = HEAP.peak(|| vec![0u8; 1000]);
/// assert!(used < HEAP_SIZE / 2, "heap: {used} of {HEAP_SIZE} bytes");
/// ```
#[derive(Debug, Default)]
pub struct HeapMeter {
    /// Bytes in use.
    used: AtomicUsize,
    /// The most bytes in use at once since the last [`peak`](Self::peak) started.
    peak: AtomicUsize,
}

impl HeapMeter {
    /// A meter with nothing counted yet.
    pub const fn new() -> Self {
        Self {
            used: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    /// Runs `f`, and gives what it returns, with the most bytes in use at once while it ran, above
    /// those in use when it started.
    pub fn peak<R>(&self, f: impl FnOnce() -> R) -> (R, usize) {
        let start = self.used.load(Relaxed);
        self.peak.store(start, Relaxed);
        let result = f();
        (result, self.peak.load(Relaxed).saturating_sub(start))
    }
}

// SAFETY: the system's allocator does the allocating; the meter only counts.
unsafe impl GlobalAlloc for HeapMeter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees on `layout`, passed on.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let used = self.used.fetch_add(layout.size(), Relaxed) + layout.size();
            self.peak.fetch_max(used, Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's guarantees, passed on: `ptr` came from `alloc`, with `layout`.
        unsafe { System.dealloc(ptr, layout) };
        self.used.fetch_sub(layout.size(), Relaxed);
    }
}
