//! The uptime clock, which timestamps the logs: TIM5, a 32-bit timer, counting microseconds from
//! early in the kernel's init, extended to 64 bits by counting its overflows.
//!
//! It counts in hardware, so it keeps time while interrupts are disabled, as they are during
//! `init`. SysTick's monotonic, which times the tasks, counts in its interrupt, so it stands still
//! there.

use core::sync::atomic::{AtomicU32, Ordering};

use stm32f4xx_hal::{
    pac::{TIM5, tim5::RegisterBlock},
    rcc::Rcc,
    timer::FTimer,
};

/// Overflows of TIM5's count: one every 71.6 minutes.
static OVERFLOWS: AtomicU32 = AtomicU32::new(0);

/// Starts counting, from 0.
pub fn start(tim5: TIM5, rcc: &mut Rcc) {
    // Enables and resets TIM5, which leaves its auto-reload at its maximum, and sets its
    // prescaler for 1 MHz.
    let tim5 = FTimer::<TIM5, 1_000_000>::new(tim5, rcc).release();
    // An update event loads the prescaler. The flag it raises is not an overflow.
    tim5.egr().write(|w| w.ug().set_bit());
    tim5.sr().write(|w| w.uif().clear_bit());
    tim5.dier().modify(|_, w| w.uie().set_bit());
    tim5.cr1().modify(|_, w| w.cen().set_bit());
}

/// Counts an overflow: what TIM5's interrupt does.
pub fn on_overflow() {
    // Both at once, for `uptime_us`, which may preempt this.
    critical_section::with(|_| {
        registers().sr().write(|w| w.uif().clear_bit());
        OVERFLOWS.fetch_add(1, Ordering::Relaxed);
    });
}

/// Microseconds since `start`, 0 before.
pub fn uptime_us() -> u64 {
    critical_section::with(|_| {
        let tim5 = registers();
        let count = tim5.cnt().read().bits();
        let mut overflows = OVERFLOWS.load(Ordering::Relaxed);
        // An overflow that the interrupt has not counted yet, because interrupts are disabled or
        // it is pending. If the count read is past half, it came before that overflow.
        if tim5.sr().read().uif().bit_is_set() && count < u32::MAX / 2 {
            overflows += 1;
        }
        (u64::from(overflows) << 32) | u64::from(count)
    })
}

/// TIM5's registers, which `start` owned: from then on, they are only read, but for the clearing
/// of the overflow flag in `on_overflow`.
fn registers() -> &'static RegisterBlock {
    // SAFETY: a peripheral's registers are always mapped. Before `start`, TIM5's clock is off,
    // and they read as 0.
    unsafe { &*TIM5::ptr() }
}
