//! The uptime clock, which timestamps the logs and times embassy's USB host: TIM5, a 32-bit timer,
//! counting microseconds from early in the kernel's init, extended to 64 bits by counting its
//! overflows. Its compare channel 1 wakes the earliest of embassy-time's timers.
//!
//! It counts in hardware, so it keeps time while interrupts are disabled, as they are during
//! `init`. SysTick's monotonic, which times the tasks, counts in its interrupt, so it stands still
//! there.
//!
//! embassy-time's timers wait in embassy's generic queue: RTIC's wakers carry no timer of their
//! own, as embassy's executor's do.

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use core::task::Waker;

use critical_section::{CriticalSection, Mutex};
use embassy_time_driver::Driver;
use embassy_time_queue_utils::Queue;
use stm32f4xx_hal::{
    pac::{TIM5, tim5::RegisterBlock},
    rcc::Rcc,
    timer::FTimer,
};

/// SR's update flag, the overflow.
const UIF: u32 = 1 << 0;
/// SR's compare channel 1 flag, the alarm.
const CC1IF: u32 = 1 << 1;

/// Overflows of TIM5's count: one every 71.6 minutes.
static OVERFLOWS: AtomicU32 = AtomicU32::new(0);

/// embassy-time's timers waiting, earliest first.
static QUEUE: Mutex<RefCell<Queue>> = Mutex::new(RefCell::new(Queue::new()));

/// embassy-time's clock: this one, at 1 MHz (its `tick-hz-1_000_000` feature).
struct Tim5Driver;

embassy_time_driver::time_driver_impl!(static DRIVER: Tim5Driver = Tim5Driver);

impl Driver for Tim5Driver {
    fn now(&self) -> u64 {
        uptime_us()
    }

    fn schedule_wake(&self, at: u64, waker: &Waker) {
        critical_section::with(|cs| {
            if QUEUE.borrow_ref_mut(cs).schedule_wake(at, waker) {
                run_queue(cs);
            }
        });
    }
}

/// Starts counting, from 0.
pub fn start(tim5: TIM5, rcc: &mut Rcc) {
    // Enables and resets TIM5, which leaves its auto-reload at its maximum, and sets its
    // prescaler for 1 MHz.
    let tim5 = FTimer::<TIM5, 1_000_000>::new(tim5, rcc).release();
    // An update event loads the prescaler. The flag it raises is not an overflow.
    tim5.egr().write(|w| w.ug().set_bit());
    clear_flags(UIF | CC1IF);
    tim5.dier().modify(|_, w| w.uie().set_bit());
    tim5.cr1().modify(|_, w| w.cen().set_bit());
}

/// TIM5's interrupt: counts an overflow, then wakes the timers due and sets the next alarm.
pub fn on_interrupt() {
    critical_section::with(|cs| {
        let flags = registers().sr().read().bits();
        if flags & UIF != 0 {
            // Both at once, for `uptime_us`, which may preempt this.
            clear_flags(UIF);
            OVERFLOWS.fetch_add(1, Ordering::Relaxed);
        }
        if flags & CC1IF != 0 {
            clear_flags(CC1IF);
        }
        run_queue(cs);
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

/// Wakes the timers due, then sets the alarm for the next one.
fn run_queue(cs: CriticalSection) {
    loop {
        let next = QUEUE.borrow_ref_mut(cs).next_expiration(uptime_us());
        if set_alarm(next) {
            return;
        }
    }
}

/// Sets the alarm for `at`, or turns it off when nothing waits (`u64::MAX`). Returns `false` if
/// `at` has passed already, so that the queue runs again.
///
/// The compare channel only sees the count's low 32 bits, so the alarm is set only for a moment
/// in the current overflow period. A later one waits for the overflow interrupt, which runs the
/// queue again.
fn set_alarm(at: u64) -> bool {
    let tim5 = registers();
    tim5.dier().modify(|_, w| w.cc1ie().clear_bit());
    let now = uptime_us();
    if at <= now {
        return false;
    }
    if at >> 32 != now >> 32 {
        return true;
    }
    // The low 32 bits of `at`, by construction.
    tim5.ccr1().write(|w| unsafe { w.bits(at as u32) });
    clear_flags(CC1IF);
    tim5.dier().modify(|_, w| w.cc1ie().set_bit());
    // If the count passed `at` while it was being set, the compare may have been missed.
    uptime_us() < at
}

/// Clears status flags. They clear on a 0 and ignore a 1, so the others stay as they are.
fn clear_flags(flags: u32) {
    // SAFETY: SR's flags are all rc_w0: writing 1 leaves a flag as it is.
    registers().sr().write(|w| unsafe { w.bits(!flags) });
}

/// TIM5's registers, which `start` owned: from then on, only this module touches them.
fn registers() -> &'static RegisterBlock {
    // SAFETY: a peripheral's registers are always mapped. Before `start`, TIM5's clock is off,
    // and they read as 0.
    unsafe { &*TIM5::ptr() }
}
