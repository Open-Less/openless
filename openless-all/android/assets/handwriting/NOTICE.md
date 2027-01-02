# OpenLess Ink Templates

Modified 2026-12-09 by OpenLess from Make Me a Hanzi `graphics.txt`:
https://github.com/skishore/makemeahanzi/blob/bddc96d41bef78427ed0e034e9f7e31d71fd1b92/graphics.txt

Original graphics SHA-256: `a28c478b5178e98f67f510b2d52fde08a69dc664654ef43498253b9b764d46ee`.

Copyright (C) 1999 Arphic Technology Co., Ltd. Glyph data is distributed under the **Arphic Public License**, reproduced unmodified in `ARPHICPL.TXT`. See also unmodified upstream `UPSTREAM-COPYING`. This data is freely redistributable under that license and comes WITHOUT WARRANTY.

Changes: removed SVG outlines; retained only the 9573 glyphs' ordered stroke medians, encoded as compact JSON lines in a deterministic gzip stream named `openless-ink-templates.bin` (the `.bin` extension prevents Android aapt from automatically decompressing `.gz` assets). The stream's first line repeats this modification/license notice. Data changes remain freely available in this repository under APL; the independent Kotlin matching implementation does not derive from font software.

Reproduce with `scripts/prepare-handwriting-templates.py graphics.txt assets/handwriting/openless-ink-templates.bin`, using the pinned source above. No runtime network request, GMS, downloaded executable code, dictionary text, or editor content is involved. Write a single Chinese character in pen order; this is not a cursive or multi-character recognition model.
