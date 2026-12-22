"""Stage the same pinned OLX bundle as Android, excluding Android-only models."""
import hashlib
import json
from pathlib import Path
import sys
import zipfile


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
    finally:
        if archive:
            archive.close()


if __name__ == '__main__':
    stage(Path(sys.argv[1]), None if sys.argv[2] == '--check' else Path(sys.argv[2]))
