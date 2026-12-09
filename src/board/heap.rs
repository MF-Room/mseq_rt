use core::mem::MaybeUninit;
use embedded_alloc::LlffHeap as Heap;

/// Size of the allocator arena, in bytes.
///
/// The STM32F413CHU6 has 320 KiB of SRAM. The heap holds what the app loads from the store (its
/// objects in objshelf's cache, of up to [`CACHE_BYTES`](crate::CACHE_BYTES), and its own
/// copies), the per-tick `Vec<Instruction>` and the input batches, with room to spare, and leaves
/// most of the rest to the stack. It lives in `.bss`, so it costs no flash.
pub const HEAP_SIZE: usize = 128 * 1024;

#[global_allocator]
static HEAP: Heap = Heap::empty();

pub fn init() {
    static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];
    unsafe { HEAP.init(&raw mut HEAP_MEM as usize, HEAP_SIZE) }
}

/// Bytes allocated.
pub fn used() -> usize {
    HEAP.used()
}
