CHIP := --chip STM32F413CHUx
GDB ?= arm-none-eabi-gdb
PACKAGE := -p kernel
BIN := mseq.bin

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

program:
	$(MAKE) build
	cargo objcopy --release -- -O binary $(BIN)
	#stm32flash -w $(BIN) -v -g 0x0 /dev/ttyUSB0
	stm32flash -w $(BIN) -v -g 0x0 /dev/tty.usbserial-2320

# `cargo size` builds first and locates the artefact itself, so there is no target triple
# or profile hardcoded here. `-A` lists sections: flash is .vector_table + .text + .rodata
# + .data, since .data lives in RAM but its initialisers are stored in flash.
size:
	cargo size $(PACKAGE) --release -- -A

.PHONY: flash rtt build gdb_server gdb flash_debug program size
