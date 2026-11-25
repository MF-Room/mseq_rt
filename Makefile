CHIP := --chip STM32F413CHUx
GDB ?= arm-none-eabi-gdb
PACKAGE := -p kernel
BIN := mseq.bin
# The board's USB-C port, through its CP2102N: /dev/ttyUSB0 on Linux, /dev/cu.usbserial-* on macOS.
SERIAL ?= /dev/ttyUSB0

flash:
	cargo flash $(CHIP) $(PACKAGE) -- -r

rtt:
	cargo run $(PACKAGE) -r

build:
	cargo build $(PACKAGE) -r

gdb_server:
	$(MAKE) flash_debug
	probe-rs gdb $(CHIP)

gdb:
	 $(GDB) -x init.gdb target/thumbv7em-none-eabihf/debug/kernel

flash_debug:
	cargo flash $(CHIP) $(PACKAGE)

# Through the STM32 bootloader, without a probe: hold BOOT, press RESET, release BOOT.
program:
	$(MAKE) build
	cargo objcopy --release -- -O binary $(BIN)
	stm32flash -w $(BIN) -v -g 0x08000000 $(SERIAL)

# `cargo size` builds first and locates the artefact itself, so there is no target triple
# or profile hardcoded here. `-A` lists sections: flash is .vector_table + .text + .rodata
# + .data, since .data lives in RAM but its initialisers are stored in flash.
size:
	cargo size $(PACKAGE) --release -- -A

# The tester is a host tool: it builds from its own directory, for the host.
lint:
	cargo fmt --all --check
	cargo clippy $(PACKAGE) -p driver -p user --release -- -D warnings
	cd tester && cargo fmt --check && cargo clippy --release -- -D warnings

# Hardware-in-the-loop tests (see scripts/hil.sh): all of them, or SCENARIOS="master slave store".
hil:
	scripts/hil.sh $(SCENARIOS)

.PHONY: flash rtt build gdb_server gdb flash_debug program size lint hil
