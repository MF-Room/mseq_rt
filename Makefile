CHIP := --chip STM32F413CHUx
GDB ?= arm-none-eabi-gdb
# The firmware: the demo, built in demo/ for the board, with its `board` profile (`board-debug`
# for gdb).
TARGET := thumbv7em-none-eabihf
BOARD := --target $(TARGET) --profile board
BOARD_DEBUG := --target $(TARGET) --profile board-debug
# mseq_link, which writes the firmware through the board's USB-C port, without a probe.
MSEQ_LINK ?= ../mseq_link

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

# Through the USB-C port alone, with mseq_link, which finds the board's port and asks for its
# bootloader when it doesn't answer: hold BOOT, press and release RESET, release BOOT.
program:
	$(MAKE) build
	cargo run --release --manifest-path $(MSEQ_LINK)/Cargo.toml --example program_app -- \
		$(CURDIR)/demo/target/$(TARGET)/board/demo

# `cargo size` builds first and locates the artefact itself. `-A` lists sections: flash is
# .vector_table + .text + .rodata + .data, since .data lives in RAM but its initialisers are
# stored in flash.
size:
	cd demo && cargo size $(BOARD) -- -A

# mseq_rt for the desktop and for the board, then the demo on both, then the tester, each from its
# own directory.
lint:
	cargo fmt --check
	cargo clippy --all-targets --all-features -- -D warnings -D missing_docs
	cargo clippy --target $(TARGET) -- -D warnings -D missing_docs
	cd demo && cargo fmt --check && cargo clippy --all-targets -- -D warnings -D missing_docs \
		&& cargo clippy $(BOARD) -- -D warnings -D missing_docs
	cd tester && cargo fmt --check && cargo clippy --release -- -D warnings -D missing_docs

# The desktop runner's, the sim's and `project`'s tests, then the demo's, run by the sim, on the
# host.
test:
	cargo test --all-features
	cd demo && cargo test

# The guide's schematic, docs/loading.tex, into guide/tracks.md as an SVG. Needs latex and dvisvgm.
guide_svg:
	python3 scripts/guide_svg.py

# Hardware-in-the-loop tests (see scripts/hil.sh): all of them, or SCENARIOS="master slave store".
hil:
	scripts/hil.sh $(SCENARIOS)

.PHONY: flash rtt build gdb_server gdb flash_debug program size lint test guide_svg hil
