"""Rebuild the desktop catalog from the eight shared dictionaries."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CODES = ("en", "zh-CN", "zh-TW", "ja", "ko", "es", "fr", "de")


def leaves(value, path=""):
    if isinstance(value, str):
        yield path, value
        return
    entries = value.items() if isinstance(value, dict) else enumerate(value)
    for key, child in entries:
        yield from leaves(child, f"{path}.{key}" if path else str(key))


def catalog(code):
    path = ROOT.parents[1] / "shared" / "locales" / f"{code}.json"
    return dict(leaves(json.loads(path.read_text(encoding="utf-8"))))


columns = [catalog(code) for code in CODES]
keys = columns[0].keys()
for code, column in zip(CODES, columns):
    if column.keys() != keys:
        raise ValueError(f"{code} differs from English: {column.keys() ^ keys}")

target = ROOT / "assets" / "desktop.json"
rows = {key: [column[key] for column in columns] for key in keys}
# Existing desktop-specific descriptions differ from the mobile descriptions.
desktop = json.loads(target.read_text(encoding="utf-8"))
for key in ("modal.descriptions.general", "settings.generalPages.capsuleDesc",
            "settings.recording.capsuleTranscriptDesc"):
    rows[key] = desktop[key]
lines = [f"  {json.dumps(k, ensure_ascii=False)}: {json.dumps(v, ensure_ascii=False)}"
         for k, v in rows.items()]
target.write_text("{\n" + ",\n".join(lines) + "\n}\n", encoding="utf-8")
