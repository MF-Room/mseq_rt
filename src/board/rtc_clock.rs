//! The RTC, on the 32.768 kHz LSE crystal, as the sequencer's time base: its wakeup timer ticks
//! the master clock, and its sub-second counter timestamps the Clocks a slave receives.

use stm32f4xx_hal::{
    pac::{EXTI, PWR, RCC, RTC},
    prelude::*,
    rtc::{Event, LSEClockMode, Rtc},
};

/// The wakeup timer counts RTCCLK / 2, the finest it can: 16384 Hz, 61.035 µs a count.
const WAKEUP_HZ: u64 = 32_768 / 2;
/// One wakeup count, as the HAL truncates it when it converts an interval into counts.
const WAKEUP_COUNT_US: u32 = (1_000_000 / WAKEUP_HZ) as u32;

/// Synchronous and asynchronous prescalers: `RTC_SSR` counts down at RTCCLK / (`PREDIV_A` + 1),
/// 16384 Hz, which is as fine as its shadow copy is refreshed (every 2 RTCCLK cycles; `PREDIV_A`
/// = 0 is not allowed anyway), and the calendar still ticks at 1 Hz.
const PREDIV_S: u16 = 16_383;
const PREDIV_A: u8 = 1;
const TICKS_PER_SECOND: u32 = PREDIV_S as u32 + 1;

/// Starts the RTC on the LSE.
pub fn new(regs: RTC, rcc: &mut RCC, pwr: &mut PWR) -> Rtc {
    Rtc::with_config(regs, rcc, pwr, LSEClockMode::Oscillator, PREDIV_S, PREDIV_A)
}

/// The master clock: the RTC wakeup timer, firing every tick period.
///
/// The timer reloads by itself, so it is only reprogrammed when the period changes: reprogramming
/// restarts its count, and doing it on every tick, as the firmware did, added the interrupt
/// latency and the reprogramming time to every period. The desktop schedules each tick against an
/// absolute deadline instead; here the period is the nearest whole count of 61 µs, within 0.15 %
/// at 120 BPM.
pub struct MasterClock {
    rtc: Rtc,
    /// The timer's period, in wakeup counts.
    count: u32,
}

impl MasterClock {
    /// Ticks every `period_us` from now on.
    pub fn start(rtc: Rtc, exti: &mut EXTI, period_us: u64) -> Self {
        let mut clock = Self { rtc, count: 0 };
        clock.set_period(period_us);
        clock.rtc.listen(exti, Event::Wakeup);
        clock
    }

    /// Acknowledges a tick, and moves to `period_us` if the period changed.
    pub fn on_wakeup(&mut self, period_us: u64) {
        self.rtc.clear_interrupt(Event::Wakeup);
        self.set_period(period_us);
    }

    /// Acknowledges a tick, and stops ticking.
    pub fn stop(&mut self) {
        self.rtc.clear_interrupt(Event::Wakeup);
        self.rtc.disable_wakeup();
    }

    fn set_period(&mut self, period_us: u64) {
        // Nearest count. The longest period, 2.5 s at 1 BPM, is 40960 counts: the timer takes up
        // to 65536 in this mode.
        let count = ((period_us * WAKEUP_HZ + 500_000) / 1_000_000).max(1) as u32;
        if count == self.count {
            return;
        }
        self.count = count;
        // In counts of the HAL's truncated duration, so that it programs exactly `count`.
        self.rtc
            .enable_wakeup((count * WAKEUP_COUNT_US).micros().into());
    }
}

/// A time read from the RTC: its count of 1/16384 s within the current minute.
#[derive(Clone, Copy)]
pub struct Timestamp(u32);

impl Timestamp {
    /// Reads the RTC.
    ///
    /// `RTC_SSR` counts down from `PREDIV_S` once per second, so pairing it with the seconds field
    /// gives a count that rises monotonically and wraps every minute. The register sequence
    /// mirrors `Rtc::get_datetime`: the HAL leaves `BYPSHAD` clear, so the shadow registers must
    /// be synchronised (RSF) before reading, `RTC_DR` must be read to release the lock that
    /// reading `RTC_SSR` takes on them, and RSF must be cleared so the next call samples afresh.
    pub fn now(rtc: &mut Rtc) -> Self {
        while rtc.regs.isr().read().rsf().bit_is_clear() {}
        let ss = u32::from(rtc.regs.ssr().read().ss().bits());
        let tr = rtc.regs.tr().read();
        let _ = rtc.regs.dr().read();
        rtc.regs.isr().modify(|_, w| w.rsf().clear_bit());

        let seconds = u32::from(tr.st().bits()) * 10 + u32::from(tr.su().bits());
        let prediv_s = u32::from(PREDIV_S);
        Self(seconds * TICKS_PER_SECOND + (prediv_s - ss.min(prediv_s)))
    }

    /// Milliseconds from `earlier` to `self`, truncated as the desktop's `as_millis`, for
    /// intervals shorter than a minute.
    pub fn millis_since(self, earlier: Self) -> u32 {
        let wrap = 60 * TICKS_PER_SECOND;
        ((self.0 + wrap - earlier.0) % wrap) * 1000 / TICKS_PER_SECOND
    }
}
