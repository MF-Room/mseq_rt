//! What the MCU tells about itself, for the boot banner: its unique ID, and what reset it.

use core::fmt;

use stm32f4xx_hal::{pac::RCC, signature::Uid};

/// The MCU's 96-bit unique ID, displayed as one hexadecimal number.
pub struct UniqueId;

impl fmt::Display for UniqueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The ID's bytes in address order: the die's X and Y on its wafer, the wafer's number,
        // then the lot's.
        let uid = Uid::get();
        let [x0, x1] = uid.x().to_le_bytes();
        let [y0, y1] = uid.y().to_le_bytes();
        let mut bytes = [x0, x1, y0, y1, uid.waf_num(), 0, 0, 0, 0, 0, 0, 0];
        bytes[5..].copy_from_slice(uid.lot_num().as_bytes());
        bytes
            .iter()
            .rev()
            .try_for_each(|byte| write!(f, "{byte:02X}"))
    }
}

/// What caused the last reset, from the reset flags of `RCC_CSR`, which this then clears: they
/// add up over resets until cleared.
pub fn take_reset_cause(rcc: &RCC) -> &'static str {
    let flags = rcc.csr().read();
    // A power-on also sets the brown-out flag, and any reset sets the pin's, since the MCU holds
    // NRST low while it resets: the specific flags first.
    let cause = if flags.lpwrrstf().bit_is_set() {
        "low-power"
    } else if flags.wwdgrstf().bit_is_set() {
        "window watchdog"
    } else if flags.wdgrstf().bit_is_set() {
        "independent watchdog"
    } else if flags.sftrstf().bit_is_set() {
        "software"
    } else if flags.porrstf().bit_is_set() {
        "power-on"
    } else if flags.borrstf().bit_is_set() {
        "brown-out"
    } else if flags.padrstf().bit_is_set() {
        "reset pin"
    } else {
        "unknown"
    };
    rcc.csr().modify(|_, w| w.rmvf().set_bit());
    cause
}
