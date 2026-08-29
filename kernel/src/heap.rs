use core::mem::MaybeUninit;
use embedded_alloc::LlffHeap as Heap;

/// Size of the allocator arena, in bytes.
///
/// The STM32F413CHU6 has 320 KiB of SRAM and this firmware's statics occupy under 3 KiB,
/// so this is sized for comfort rather than scarcity: it holds the deserialised tracks,
/// the MIDI queue buffers and the per-tick `Vec<Instruction>` with room to spare, and
/// still leaves the best part of 290 KiB for the stack. It lives in `.bss`, so it costs
/// no flash.
const HEAP_SIZE: usize = 32 * 1024;

#[global_allocator]
static HEAP: Heap = Heap::empty();

pub fn allocator_init() {
    static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];
    unsafe { HEAP.init(&raw mut HEAP_MEM as usize, HEAP_SIZE) }
}
