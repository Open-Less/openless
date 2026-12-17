#!/usr/bin/env python3
"""Reject stale inlined Theme $r IDs against this build's restool table.

Hvigor may reuse protoBin even when added resources renumber the resource table.
Run after the clean native build, before signing. No SDK/runtime APIs required.
"""
from pathlib import Path
import re
import sys


def verify_theme(project: Path, relative: str) -> int:
    source = project / 'entry/src/main/ets' / relative
    table = project / 'entry/build/default/intermediates/res/default/ResourceTable.txt'
    ids = {name: int(value, 16) for name, value in
           re.findall(r'^color\s+(\S+)\s+(0x[0-9a-fA-F]+)$', table.read_text(), re.M)}
    names = re.findall(r"\$r\('app\.color\.(\w+)'\)", source.read_text())
    if not names:
        raise ValueError('Theme has no semantic color resource references')
    expected = [ids[name] for name in names]
    cache = project / 'entry/build/default/cache'
    compiled = [p for p in cache.rglob(source.stem + '.ts')
                if ('/esmodule/debug/entry/src/main/ets/' + str(Path(relative).parent) + '/') in p.as_posix()]
    if not compiled:
        raise ValueError(f'Missing compiled debug {source.stem}.ts; cannot verify resource IDs')
    for path in compiled:
        actual = [int(value) for value in re.findall(r'"id"\s*:\s*(\d+)', path.read_text())]
        if actual != expected:
            mismatch = next((i for i, pair in enumerate(zip(actual, expected))
                             if pair[0] != pair[1]), min(len(actual), len(expected)))
            name = names[mismatch] if mismatch < len(names) else '<extra resource>'
            raise ValueError(f'Stale compiled resource IDs: {name} at index {mismatch}; '
                             f'clean entry/build and .hvigor before rebuilding ({path})')
    return len(expected)


def verify(project: Path) -> int:
    count = verify_theme(project, 'common/Theme.ets')
    # Older isolated fixtures need only the main theme. A real IME theme must
    # have matching compiled artifacts too; never silently skip its new IDs.
    if (project / 'entry/src/main/ets/inputmethod/ImeTheme.ets').exists():
        count += verify_theme(project, 'inputmethod/ImeTheme.ets')
    return count


if __name__ == '__main__':
    try:
        count = verify(Path(sys.argv[1]))
        print(f'Harmony semantic color IDs verified: {count} references match restool')
    except (IndexError, KeyError, OSError, ValueError) as error:
        sys.exit(str(error))
