//! USB MIDI, the third MIDI input: the STM32's OTG_FS port as a USB host, for one USB MIDI keyboard
//! or controller on the USB-C port USB2, plugged in directly. The board powers it.
//!
//! embassy's Synopsys OTG driver runs the port, on stm32f4xx-hal and RTIC: this module is the glue
//! that embassy-stm32 does for its own HAL. embassy-usb's MIDI class opens the device's USB MIDI
//! 1.0 interface. The messages of all its virtual cables are the input [`USB_MIDI`], parsed as the
//! DIN inputs' bytes are, and queued the same way: the app gets the channel messages, and the
//! clock the transport in slave mode.
//!
//! | Function | Pin | |
//! |---|---|---|
//! | D-, D+ | PA11, PA12 | OTG_FS, AF10 |
//! | Port power on (U9's EN) | PB9 | Pulled down: off at reset, and on once the host runs. U9 gives the 5 V only once a device is plugged in |
//! | Power fault (U9's and U10's FAULT) | PB5 | Low on an overcurrent |
//! | Device plugged in (U9's SINK) | PB8 | Unused: the port sees the device itself |
//! | USB MIDI LED (D9) | PA5 | Lit when low |
//!
//! The LED flashes for each message from the device, and stays lit [`READY_MS`] once a MIDI device
//! is ready. The v1.0 board has no USB2 and leaves these pins unconnected: the host then waits
//! for a device that never comes.

use embassy_futures::select::{Either, Either3, select, select3};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, NoopRawMutex};
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};
use embassy_usb::class::midi::host::{MidiError, MidiHost, MidiReceiver};
use embassy_usb::driver::host::{DeviceEvent, UsbHostAllocator, UsbHostController};
use embassy_usb::host::{BusController, BusRoute, BusState, EnumerationError};
use embassy_usb_synopsys_otg::PhyType;
use embassy_usb_synopsys_otg::host::{
    HostStateStorage, OtgHost, OtgHostInstance, on_host_interrupt,
};
use embassy_usb_synopsys_otg::otg_v1::Otg;
use log::{info, warn};
use stm32f4xx_hal::gpio::{Input, Output, PA5, PA11, PA12, PB5, PB8, PB9, PinState, Speed};
use stm32f4xx_hal::pac;
use stm32f4xx_hal::rcc::Clocks;

use crate::board::midi::input::{InputSender, MidiParser, TransportSender, queue};
use crate::input::USB_MIDI;

/// The F413's OTG_FS host channels.
const CHANNELS: usize = 12;

/// The OTG_FS FIFO RAM, 1.25 KiB, in 32-bit words.
const FIFO_DEPTH_WORDS: u16 = 320;

/// The OTG_FS registers' base address.
const OTG_FS_BASE: usize = 0x5000_0000;

/// Room for the configuration descriptor. A MIDI keyboard's takes a few hundred bytes. A device
/// that is also a USB sound card lists its audio formats too, which can take more than 1 KiB.
const CONFIG_BUF_LEN: usize = 2048;

/// One bulk transfer: a full-speed bulk endpoint's maximum, 16 USB-MIDI event packets.
const MIDI_BUF_LEN: usize = 64;

/// How long the LED stays lit for a message, in ms.
const FLASH_MS: u64 = 20;

/// How long the LED stays lit once a MIDI device is ready, in ms.
pub const READY_MS: u64 = 500;

/// The state that the driver and the interrupt share.
static STATE: HostStateStorage<CHANNELS> = HostStateStorage::new(CriticalSectionRawMutex::new());

/// The port's pins, but D- and D+, which `init` hands to OTG_FS.
pub struct Port {
    /// U9's EN: high turns the port's power on.
    power: PB9<Output>,
    /// U9's and U10's FAULT: low on an overcurrent.
    fault: PB5<Input>,
    /// D9's cathode: low lights it.
    led: PA5<Output>,
}

/// The pins of the port: [`init`] takes them.
pub struct Pins {
    pub dm: PA11,
    pub dp: PA12,
    pub power: PB9,
    pub fault: PB5,
    pub sink: PB8,
    pub led: PA5,
}

/// Sets up the port, with its power off: its pins, OTG_FS's clock and a reset of OTG_FS. [`run`]
/// then serves it, and the OTG_FS interrupt must call [`on_interrupt`].
pub fn init(pins: Pins, clocks: &Clocks) -> Port {
    // The port runs on the PLL's 48 MHz output.
    let usb_clock = clocks.pll48clk().map(|hz| hz.raw());
    assert!(
        usb_clock.is_some_and(|hz| hz.abs_diff(48_000_000) <= 120_000),
        "USB needs a 48 MHz clock, it has {usb_clock:?}"
    );
    // D- and D+ in AF10, OTG_FS. They stay so: nothing else takes them.
    let _dm = pins.dm.into_alternate::<10>().speed(Speed::VeryHigh);
    let _dp = pins.dp.into_alternate::<10>().speed(Speed::VeryHigh);
    // SAFETY: AHB2ENR and AHB2RSTR's OTG_FS bits are this module's alone: the HAL's `Rcc` doesn't
    // touch them after `freeze`.
    let rcc = unsafe { &*pac::RCC::ptr() };
    rcc.ahb2enr().modify(|_, w| w.otgfsen().set_bit());
    rcc.ahb2rstr().modify(|_, w| w.otgfsrst().set_bit());
    rcc.ahb2rstr().modify(|_, w| w.otgfsrst().clear_bit());

    // Pulled up on the board, and on the chip too: on the v1.0 board, nothing drives them.
    let _sink = pins.sink.into_pull_up_input();
    Port {
        power: pins.power.into_push_pull_output_in_state(PinState::Low),
        fault: pins.fault.into_pull_up_input(),
        led: pins.led.into_push_pull_output_in_state(PinState::High),
    }
}

/// The OTG_FS interrupt.
pub fn on_interrupt() {
    // SAFETY: called from the OTG_FS interrupt, with the port in host mode.
    unsafe { on_host_interrupt(regs(), &STATE.as_host_state()) }
}

/// Turns the port's power and the LED off, as a reset does: for the panic handler, which takes
/// the pins back.
pub fn off() {
    // SAFETY: BSRR's writes set or reset only the pins named, and the interrupts are off.
    unsafe {
        (*pac::GPIOB::ptr()).bsrr().write(|w| w.br9().set_bit());
        (*pac::GPIOA::ptr()).bsrr().write(|w| w.bs5().set_bit());
    }
}

/// Serves one device after the other, forever: queues its messages as the input [`USB_MIDI`],
/// its transport on `transport` (`Some` in slave mode).
pub async fn run(
    mut port: Port,
    mut inputs: InputSender,
    mut transport: Option<TransportSender>,
) -> ! {
    static BUS_STATE: BusState = BusState::new();
    // The driver sets the rest: the host mode, the PHY, VBUS sensing off, the FIFOs.
    let host = OtgHost::new(OtgHostInstance {
        regs: regs(),
        state: STATE.as_host_state(),
        fifo_depth_words: FIFO_DEPTH_WORDS,
        phy_type: PhyType::InternalFullSpeed,
    });
    let (mut bus_ctrl, bus) = embassy_usb::host::bus(host, &BUS_STATE);
    port.power.set_high();
    info!(target: "usb", "USB MIDI ready, waiting for a device");

    loop {
        let speed = bus_ctrl.wait_for_connection().await;
        let mut config_buf = [0u8; CONFIG_BUF_LEN];
        let (enum_info, config_len) = match bus
            .enumerate(BusRoute::Direct(speed), &mut config_buf)
            .await
        {
            Ok(enumerated) => enumerated,
            Err(EnumerationError::ConfigBufferTooSmall(len)) => {
                warn!(
                    target: "usb",
                    "USB MIDI: the device's description takes {len} bytes, more than the \
                     {CONFIG_BUF_LEN} the board has room for"
                );
                unplugged(&mut bus_ctrl, &port).await;
                continue;
            }
            Err(e) => {
                warn!(target: "usb", "USB MIDI: the device doesn't answer: {e:?}");
                unplugged(&mut bus_ctrl, &port).await;
                continue;
            }
        };
        let device = &enum_info.device_desc;
        let (vendor, product) = (device.vendor_id, device.product_id);
        let receiver =
            MidiHost::new(&bus, &config_buf[..config_len], &enum_info).map(|midi| midi.split().1);
        let mut receiver = match receiver {
            Ok(Some(receiver)) => receiver,
            Ok(None) => {
                warn!(target: "usb", "USB MIDI: {vendor:04x}:{product:04x} sends no MIDI");
                unplugged(&mut bus_ctrl, &port).await;
                continue;
            }
            Err(e) => {
                warn!(
                    target: "usb",
                    "USB MIDI: {vendor:04x}:{product:04x} is not a MIDI device: {e:?}"
                );
                unplugged(&mut bus_ctrl, &port).await;
                continue;
            }
        };
        info!(target: "usb", "USB MIDI: {vendor:04x}:{product:04x} ready");

        let flashes = Signal::<NoopRawMutex, u64>::new();
        flashes.signal(READY_MS);
        let session = receive(&mut receiver, &flashes, &mut inputs, transport.as_mut());
        let ended = select3(
            wait_for_disconnect(&mut bus_ctrl),
            session,
            flash(&mut port.led, &flashes),
        )
        .await;
        port.led.set_high();
        match ended {
            Either3::Second(e) => {
                warn!(target: "usb", "USB MIDI: the device stopped: {e:?}");
                unplugged(&mut bus_ctrl, &port).await;
            }
            Either3::First(()) | Either3::Third(_) => {
                info!(target: "usb", "USB MIDI: unplugged");
                warn_fault(&port);
            }
        }
    }
}

/// Queues the device's messages until an error: those of all its cables, but SysEx.
async fn receive<'d, A: UsbHostAllocator<'d>>(
    receiver: &mut MidiReceiver<'d, A>,
    flashes: &Signal<NoopRawMutex, u64>,
    inputs: &mut InputSender,
    mut transport: Option<&mut TransportSender>,
) -> MidiError {
    let mut buf = [0u8; MIDI_BUF_LEN];
    let mut parser = MidiParser::new();
    loop {
        let packets = match receiver.receive(&mut buf).await {
            Ok(packets) => packets,
            Err(e) => return e,
        };
        for packet in packets {
            if packet.packet().is_sysex() {
                continue;
            }
            // A packet holds a whole message, which the parser completes on its last byte.
            for &byte in packet.data() {
                if let Some(message) = parser.parse(byte) {
                    queue(USB_MIDI, message, inputs, transport.as_deref_mut());
                }
            }
        }
        flashes.signal(FLASH_MS);
    }
}

/// Lights the LED for each flash signalled, as long as it asks, in ms. Never ends.
async fn flash(led: &mut PA5<Output>, flashes: &Signal<NoopRawMutex, u64>) -> ! {
    loop {
        let mut until = Instant::now() + Duration::from_millis(flashes.wait().await);
        led.set_low();
        while let Either::First(ms) = select(flashes.wait(), Timer::at(until)).await {
            until = until.max(Instant::now() + Duration::from_millis(ms));
        }
        led.set_high();
    }
}

/// Waits until the device is unplugged, after it failed, then says if it drew too much.
async fn unplugged<'d, C: UsbHostController<'d>>(bus_ctrl: &mut BusController<'d, C>, port: &Port) {
    warn_fault(port);
    wait_for_disconnect(bus_ctrl).await;
    info!(target: "usb", "USB MIDI: unplugged");
}

/// Waits until the device is unplugged.
async fn wait_for_disconnect<'d, C: UsbHostController<'d>>(bus_ctrl: &mut BusController<'d, C>) {
    while bus_ctrl.wait_for_device_event().await != DeviceEvent::Disconnected {}
}

/// Says if the power switches report an overcurrent: the device draws too much.
fn warn_fault(port: &Port) {
    if port.fault.is_low() {
        warn!(target: "usb", "USB MIDI: power fault, the device draws too much current");
    }
}

fn regs() -> Otg {
    // SAFETY: OTG_FS's registers are mapped at that address on every STM32F4.
    unsafe { Otg::from_ptr(OTG_FS_BASE as *mut ()) }
}
