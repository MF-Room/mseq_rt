#!/usr/bin/env bash
# Hardware-in-the-loop tests: the board, flashed through the STLink with the demo, against desktop
# mseq running the same app, through the host's MIDI interface (see `tester/`).
#
# Usage: scripts/hil.sh [master|slave|store]...   (all three by default)
#
# The host output wired to the board's MIDI IN 1 and the host input wired to its MIDI OUT are found
# by name: set MIDI_IN1 and MIDI_OUT to override the defaults (ESI MIDIMATE eX MIDI 1 and 2). RTT
# logs go to target/hil/.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [[ $# -eq 0 ]]; then
    set -- master slave store
fi
mkdir -p target/hil

# The demo's firmware in `mode`, master or slave, whatever the switch says.
firmware() {
    local mode=$1
    (cd demo && MODE=$mode LOG_LEVEL=${LOG_LEVEL:-info} \
        cargo build --target thumbv7em-none-eabihf --profile board) >&2
    cp demo/target/thumbv7em-none-eabihf/board/demo "target/hil/demo-$mode"
    echo "target/hil/demo-$mode"
}

(cd tester && cargo build --release)
tester="tester/target/$(rustc --print host-tuple)/release/tester"

status=0
for scenario in "$@"; do
    case $scenario in
        master | store) elf=$(firmware master) ;;
        slave) elf=$(firmware slave) ;;
        *) echo "Unknown scenario: $scenario" >&2; exit 2 ;;
    esac
    echo "== $scenario"
    # The MIDI devices belong to the audio group, which a session started before joining it lacks.
    if id -nG | grep -qw audio; then
        "$tester" "$scenario" "$elf" || status=1
    else
        sg audio -c "$(printf '%q ' "$tester" "$scenario" "$elf")" || status=1
    fi
done
exit $status
