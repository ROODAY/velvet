# /// script
# requires-python = "==3.13.*"
# dependencies = ["fonttools==4.69.1", "brotli==1.2.1"]
# ///
"""Rebuilds src/assets/material-symbols-subset.woff2 from src/assets/icons.json.

Authoring-time only (nothing runs at build or runtime). uv installs the pinned Python and packages:
  uv run scripts/subset-icons.py
The source is the fontsource variable font (FILL and wght axes). The subset keeps both axes and keeps only the glyphs (and their .fill variants) for the listed icon names plus the letters the
ligature lookups read, so the "liga"-style name-to-glyph substitution still works for those names.
"""
import json
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

root = Path(__file__).resolve().parent.parent
src = root / "node_modules/@fontsource-variable/material-symbols-outlined/files/material-symbols-outlined-latin-fill-normal.woff2"
names = json.loads((root / "src/assets/icons.json").read_text())

font = TTFont(src)
order = set(font.getGlyphOrder())
missing = [n for n in names if n not in order]
assert not missing, f"not in the font: {missing}"

glyphs = {n for name in names for n in (name, name + ".fill") if n in order}
opts = subset.Options()
opts.layout_features = ["*"]
opts.layout_closure = False  # closure would pull in every icon the kept letters can spell
opts.glyph_names = False
opts.notdef_outline = True
opts.flavor = "woff2"
sub = subset.Subsetter(opts)
letters = ["underscore", "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"] + list("abcdefghijklmnopqrstuvwxyz")
sub.populate(glyphs=sorted(glyphs | {g for g in letters if g in order}))
sub.subset(font)
font.flavor = "woff2"
out = root / "src/assets/material-symbols-subset.woff2"
font.save(out)
print(out, out.stat().st_size, "bytes")
