#!/usr/bin/env python3
"""Convert pinned Make Me a Hanzi graphics medians, retaining Arphic licensing.
Usage: prepare-handwriting-templates.py graphics.txt openless-ink-templates.bin (gzip; .bin avoids aapt's automatic .gz decompression)
No network at build/runtime; download graphics.txt at SOURCE_REVISION explicitly.
"""
import gzip
import hashlib
import json
import pathlib
import sys

SOURCE_REVISION = 'bddc96d41bef78427ed0e034e9f7e31d71fd1b92'
source = pathlib.Path(sys.argv[1])
output = pathlib.Path(sys.argv[2])
source_sha256 = hashlib.sha256(source.read_bytes()).hexdigest()
assert source_sha256 == 'a28c478b5178e98f67f510b2d52fde08a69dc664654ef43498253b9b764d46ee', 'Pinned graphics.txt SHA-256 mismatch'
notice = {'notice': 'OpenLess Ink Templates: modified 2026-12-09 from Make Me a Hanzi graphics.txt; glyph outlines removed, only stroke medians retained. Copyright (C) 1999 Arphic Technology Co., Ltd. Arphic Public License; no warranty; freely redistributable under APL. See ARPHICPL.TXT.',
          'source': f'https://github.com/skishore/makemeahanzi/blob/{SOURCE_REVISION}/graphics.txt',
          'source_sha256': source_sha256}
lines = [json.dumps(notice, ensure_ascii=False)]
for line in source.read_text().splitlines():
    glyph = json.loads(line)
    if 0 < len(glyph['medians']) <= 32:
        lines.append(json.dumps([glyph['character'], glyph['medians']], ensure_ascii=False, separators=(',', ':')))
output.parent.mkdir(parents=True, exist_ok=True)
with output.open('wb') as dest:
    with gzip.GzipFile(filename='', mode='wb', fileobj=dest, mtime=0) as compressed:
        compressed.write(('\n'.join(lines) + '\n').encode())
print(f'{len(lines)-1} glyphs; {output.stat().st_size} bytes; source SHA-256 {notice["source_sha256"]}')
