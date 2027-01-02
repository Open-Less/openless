"""Stage the same pinned OLX bundle as Android, excluding Android-only models."""
import hashlib
import json
from pathlib import Path
import re
import struct
import sys
import zipfile


def character_tail(directory: Path, rows: dict[str, dict[str, int]]) -> list[list[str]]:
    path = directory / 'characters.olx'
    if not path.exists():
        return []
    data = path.read_bytes()
    manifest = json.loads((directory / 'native-olx-sources.json').read_bytes())
    if hashlib.sha256(data).hexdigest() != manifest['characters']['output_sha256'] or data[:5] != b'OLX1\x00':
        raise ValueError('invalid characters OLX')
    count, = struct.unpack_from('<I', data, 5)
    start = 9 + 4 * (count + 1)
    if start > len(data):
        raise ValueError('truncated characters OLX')
    offsets = struct.unpack_from(f'<{count + 1}I', data, 9)
    if offsets[0] or offsets[-1] != len(data) - start:
        raise ValueError('invalid characters OLX size')
    extra: dict[str, dict[str, int]] = {}
    for left, right in zip(offsets, offsets[1:]):
        key, payload = data[start + left:start + right].split(b'\0', 1)
        raw = key.decode('ascii')
        weight, = struct.unpack_from('<I', payload)
        word = payload[4:].decode()
        if not re.fullmatch('[a-z]{1,6}', raw) or len(word) != 1:
            raise ValueError('invalid character posting')
        if word not in rows.get(raw, {}):
            group = extra.setdefault(raw, {})
            group[word] = max(weight, group.get(word, 0))
    # Separate exact-only postings: never alter the eight ranking priors.
    return [['+' + key] + sorted(group, key=lambda w: (-group[w], w)) for key, group in sorted(extra.items())]


def stage_priors(project: Path, required: bool = False) -> None:
    """Compact frequency index of the two already bundled, pinned Rime dictionaries."""
    raw = project / 'entry/src/main/resources/rawfile'
    rime = raw / 'rime'
    target = raw / 'native-ime/pinyin-priors.json'
    inputs = ('ice_8105.dict.yaml', 'pinyin_simp.dict.yaml', 'rime-ice-LICENSE', 'pinyin-LICENSE')
    if not all((rime / name).is_file() for name in inputs):
        if required or target.exists():
            raise ValueError('missing Rime frequency source or license; cannot stage pinyin priors')
        return  # standalone OLX-only build
    rows: dict[str, dict[str, int]] = {}
    t9_weights: dict[str, int] = {}
    for size, name in enumerate(inputs[:2], 1):
        with (rime / name).open(encoding='utf-8') as source:
            for line in source:
                fields = line.rstrip().split('\t')
                if len(fields) != 3 or not fields[2].isdigit() or int(fields[2]) == 0:
                    continue
                text, spelling, weight = fields
                parts = spelling.split()
                if len(text) != size or len(parts) != size or not re.fullmatch('[\u3400-\u9fff]+', text):
                    continue
                if not all(re.fullmatch('[a-z]{1,6}', part) for part in parts):
                    continue
                key = parts[0] if size == 1 else ''.join(part[0] for part in parts)
                if size == 2:
                    # Ranking evidence only, never synthesize a choice or a boundary.
                    if int(weight) >= 5000:
                        path = "'".join(parts)
                        t9_weights[path] = max(t9_weights.get(path, 0), int(weight))
                        whole = rows.setdefault('=' + ''.join(parts), {})
                        whole[text] = max(whole.get(text, 0), int(weight))
                    if not re.fullmatch('[bpmfdtnlgkhjqxrzcsyw]{2}', key) or key in ('zh', 'ch', 'sh'):
                        continue
                    key = ':' + key
                group = rows.setdefault(key, {})
                group[text] = max(group.get(text, 0), int(weight))
    index = []
    for key, words in sorted(rows.items()):
        ordered = sorted(words, key=lambda word: (-words[word], word))
        if key.startswith(':'):
            # Store the lead rescue plus high-frequency native defaults worth
            # protecting (e.g. common place names). Never inject a new phrase.
            ordered = ordered[:1] + [word for word in ordered[1:] if words[word] >= 40000]
        index.append([key] + (ordered[:8] if key.startswith(':') else ordered))
    # Keep explicit boundaries, e.g. xi'an and xian must never share a score.
    index.extend(['#' + path, str(weight)] for path, weight in sorted(t9_weights.items()))
    index.extend(character_tail(target.parent, rows))
    target.parent.mkdir(parents=True, exist_ok=True)
    data = json.dumps(index, ensure_ascii=False, separators=(',', ':')).encode()
    if not target.exists() or target.read_bytes() != data:
        target.write_bytes(data)


def stage(source: Path, project: Path | None) -> None:
    archive = zipfile.ZipFile(source) if source.is_file() else None
    try:
        def read(name: str) -> bytes:
            return archive.read('assets/native-ime/' + name) if archive else (source / name).read_bytes()

        names = json.loads(read('manifest.json'))
        required = {'base.olx', 'english.olx', 'characters.olx', 'native-olx-sources.json', 'native-olx-NOTICE.md'}
        if not isinstance(names, list) or not required.issubset(names):
            raise ValueError('incomplete OpenLess native dictionary manifest')
        hashes = json.loads(read('native-olx-sources.json'))
        for name in names + ['manifest.json']:
            if Path(name).name != name or name in ('', '.', '..') or '\\' in name:
                raise ValueError('unsafe native resource filename')
            data = read(name)
            if name.endswith('.olx') and hashlib.sha256(data).hexdigest() != hashes[Path(name).stem]['output_sha256']:
                raise ValueError('wrong native dictionary digest: ' + name)
            if project:
                target = project / 'entry/src/main/resources/rawfile/native-ime' / name
                target.parent.mkdir(parents=True, exist_ok=True)
                if not target.exists() or target.read_bytes() != data:
                    target.write_bytes(data)
        if project:
            stage_priors(project)
    finally:
        if archive:
            archive.close()


if __name__ == '__main__':
    if sys.argv[1] == '--priors-only':
        stage_priors(Path(sys.argv[2]), required=True)
    else:
        stage(Path(sys.argv[1]), None if sys.argv[2] == '--check' else Path(sys.argv[2]))
