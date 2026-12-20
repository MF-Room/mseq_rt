#!/usr/bin/env python3
"""Makes the guide's schematic from docs/loading.tex, and puts it into guide/tracks.md, in place of
the <svg> there. docs.rs serves no image file, so the SVG is written into the Markdown.

Needs latex and dvisvgm. Usage, from the repository's root: `make guide_svg`.
"""
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEX = ROOT / "docs" / "loading.tex"
MD = ROOT / "guide" / "tracks.md"
# What a screen reader says. No apostrophe: it is the attribute's quote.
LABEL = (
    "Step 1: res/, CSV and MIDI files. "
    "Steps 2 and 3 are one command, cargo run or cargo load, on your computer. "
    "Step 2: load/, where mseq_tracks reads the files and DeteTrack::new builds your own. "
    "Step 3: the template writes them into the store, on your computer with cargo run, on the "
    "board with cargo load. "
    "Step 4: the app reads the tracks and plays them."
)

with tempfile.TemporaryDirectory() as tmp:
    shutil.copy(TEX, tmp)
    subprocess.run(
        ["latex", "-interaction=batchmode", TEX.name],
        cwd=tmp,
        check=True,
        stdout=subprocess.DEVNULL,
    )
    subprocess.run(
        ["dvisvgm", "--no-fonts", "--exact-bbox", "--precision=2", "--optimize",
         TEX.with_suffix(".dvi").name, "-o", "loading.svg"],
        cwd=tmp,
        check=True,
        capture_output=True,
    )
    svg = (Path(tmp) / "loading.svg").read_text()

# The <svg> element alone, without the XML declaration and dvisvgm's comment.
svg = svg[svg.index("<svg"):].strip()
# As wide as the page, at most 1.5 times as drawn: its 8 pt text then shows at the size of the
# page's text.
svg, n = re.subn(
    r"width='([\d.]+)pt' height='[\d.]+pt'",
    lambda m: f"width='100%' style='max-width:{float(m[1]) * 1.5:.0f}pt' role='img' "
    f"aria-label='{LABEL}'",
    svg,
    count=1,
)
if n != 1:
    sys.exit("dvisvgm's <svg>: no width and height in pt")
# A blank line would end Markdown's HTML block.
svg = "\n".join(line for line in svg.splitlines() if line.strip())

text = MD.read_text()
text, n = re.subn(r"<svg .*?</svg>", lambda _: svg, text, count=1, flags=re.S)
if n != 1:
    sys.exit(f"{MD.relative_to(ROOT)}: no <svg> to replace")
MD.write_text(text)
print(f"{MD.relative_to(ROOT)}: the schematic of {TEX.relative_to(ROOT)}, {len(svg)} bytes")
