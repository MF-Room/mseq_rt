CHIP := --chip STM32F413CHUx
GDB ?= arm-none-eabi-gdb
# The firmware: the demo, built in demo/ for the board, with its `board` profile (`board-debug`
# for gdb).
TARGET := thumbv7em-none-eabihf
BOARD := --target $(TARGET) --profile board
BOARD_DEBUG := --target $(TARGET) --profile board-debug
BIN := mseq.bin
# The board's USB-C port, through its CP2102N: /dev/ttyUSB0 on Linux, /dev/cu.usbserial-* on macOS.
SERIAL ?= /dev/ttyUSB0

flash:
	cd demo && cargo flash $(CHIP) -- $(BOARD)

rtt:
	cd demo && cargo board

build:
	cd demo && cargo build $(BOARD)

gdb_server:
	$(MAKE) flash_debug
	probe-rs gdb $(CHIP)

gdb:
	 $(GDB) -x init.gdb demo/target/$(TARGET)/board-debug/demo

flash_debug:
	cd demo && cargo flash $(CHIP) -- $(BOARD_DEBUG)

# Through the STM32 bootloader, without a probe: hold BOOT, press RESET, release BOOT.
program:
	$(MAKE) build
	cd demo && cargo objcopy $(BOARD) -- -O binary $(CURDIR)/$(BIN)
	stm32flash -w $(BIN) -v -g 0x08000000 $(SERIAL)

# `cargo size` builds first and locates the artefact itself. `-A` lists sections: flash is
# .vector_table + .text + .rodata + .data, since .data lives in RAM but its initialisers are
# stored in flash.
size:
	cd demo && cargo size $(BOARD) -- -A

# mseq_rt for the desktop and for the board, then the demo on both, then the tester, each from its
# own directory.
lint:
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings -D missing_docs
	cargo clippy --target $(TARGET) -- -D warnings -D missing_docs
	cd demo && cargo fmt --check && cargo clippy -- -D warnings -D missing_docs \
		&& cargo clippy $(BOARD) -- -D warnings -D missing_docs
	cd tester && cargo fmt --check && cargo clippy --release -- -D warnings -D missing_docs

# The desktop runner's tests, on the host.
test:
	cargo test

# Hardware-in-the-loop tests (see scripts/hil.sh): all of them, or SCENARIOS="master slave store".
hil:
	scripts/hil.sh $(SCENARIOS)

.PHONY: flash rtt build gdb_server gdb flash_debug program size lint test hil
