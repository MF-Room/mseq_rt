use core::mem::MaybeUninit;
use embedded_alloc::LlffHeap as Heap;

use crate::HEAP_SIZE;

#[global_allocator]
static HEAP: Heap = Heap::empty();

/// Gives the allocator its arena, of [`HEAP_SIZE`] bytes. It lives in `.bss`, so it costs no flash.
pub fn init() {
    static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];
    unsafe { HEAP.init(&raw mut HEAP_MEM as usize, HEAP_SIZE) }
}

/// Bytes allocated.
pub fn used() -> usize {
    HEAP.used()
}
