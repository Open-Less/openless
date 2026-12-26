"""Stage the same pinned OLX bundle as Android, excluding Android-only models."""
import hashlib
import json
from pathlib import Path
import re
import sys
import zipfile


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
        index.append([key] + ordered[:8])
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
