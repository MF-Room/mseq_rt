/// Halts the firmware for good, as the desktop's `run` returns once the conductor quits.
///
/// Under probe-rs, which serves semihosting, `probe-rs run` then exits with success. Without a
/// debugger, the semihosting call stops the core all the same.
pub fn exit() -> ! {
    cortex_m_semihosting::debug::exit(cortex_m_semihosting::debug::EXIT_SUCCESS);
    loop {
        cortex_m::asm::bkpt();
    }
}
