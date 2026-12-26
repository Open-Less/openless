#!/usr/bin/env python3
"""Build the English melt supplement asset from rime-ice dict sources.

The supplement (`assets/english-melt-supplement.tsv`) supplies the entries of
rime-ice's `melt_en` / `melt_en_ext` tables that are missing from -- or add an
alias code to -- the bundled frequency lexicon
(`assets/english-frequency.tsv`, FrequencyWords-derived, CC BY-SA 4.0). It is
kept as a *separate* asset on purpose: melt data is GPL-3.0 (see the
"rime-ice (including melt_eng)" entry in `assets/android-licenses.json`,
source lock da1fbe60), so it must not be merged into the CC BY-SA frequency
file or relabelled under it.

Rules (deterministic, no network):
- Source rows are the dict bodies after the `...` line, tab-separated
  `text<TAB>code`. Comment and blank lines are skipped. An optional third
  (weight) column is ignored. `melt_en` is read before `melt_en_ext`; that
  encounter order is the output order and the stable tie-break everywhere.
- VALID definition (requirement 5): a row is valid iff text and code are
  both non-empty (after stripping surrounding whitespace) and neither
  contains a control character (U+0000-U+001F or U+007F). Valid rows with a
  tab inside text/code are impossible to emit (tab is the separator), and
  the split above already bounds fields; a leading '#' in text would be
  read back as a TSV comment header, so such a text is also skipped and
  counted (none exist in the current sources).
- Preservation (requirements 1-2): EVERY valid source row is preserved as
  `text<TAB>code` with the original text verbatim and the original code
  verbatim -- no case mangling, no collapsing of distinct texts for one
  code, no exclusion of mixed-case (AutoCAD, FedEx), space-containing
  (New York for code NewYork), hyphenated, dotted or numeric forms. The
  only rows not re-emitted are (a) invalid rows (empty/control), (b) exact
  duplicate (text, code) pairs (keeping one copy preserves the mapping),
  and (c) rows that are an exact verbatim self-code `(text, code) == (w, w)`
  with `w` present verbatim in the base frequency asset: the frequency
  asset already provides that exact pair as a self-code, so re-emitting
  it would only duplicate provider data. Case (c) is the ONLY base-overlap
  suppression, counted as `base_exact_self_code_transferred` in the
  `--check`/stdout stats. Coverage is judged by the verbatim pair only:
  NEVER by a lowercase comparison. A row such as (AI, AI) or (Aaron, Aaron)
  is NOT suppressed merely because "ai"/"aaron" is a base word -- the
  verbatim pair ("AI", "AI")/("Aaron", "Aaron") is not carried by the
  base asset, so it is emitted. Rows for a base word under any other code
  (aliases such as sep->September, or a differently cased code such as
  ABC) are always emitted.
- Same code, multiple entries (requirement 4): kept all. The output is one
  row per distinct (text, code) pair in encounter order; codes are NOT
  unique in the output and no code-collision dropping happens.
- Matching is case-insensitive in the provider, with exact-code matches
  ranked first (requirement 6); this asset therefore stores codes in their
  ORIGINAL case so the provider can tell an exact match from a
  lowercase-only match. Format: `text<TAB>code` (both verbatim).
- Output order: melt_en rows in file order, then melt_en_ext-only pairs
  (pairs already emitted from melt_en are not repeated).

Usage:
    python3 scripts/build-english-melt-supplement.py SOURCE_DIRECTORY
    python3 scripts/build-english-melt-supplement.py SOURCE_DIRECTORY --check

SOURCE_DIRECTORY must contain melt_en.dict.yaml and melt_en_ext.dict.yaml.
Options: --base PATH (default assets/english-frequency.tsv),
--output PATH (default assets/english-melt-supplement.tsv), both resolved
relative to the repository root when relative.
"""

from __future__ import annotations

import argparse
import hashlib
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SOURCE_FILES = ("melt_en.dict.yaml", "melt_en_ext.dict.yaml")


def is_valid(text: str, code: str) -> bool:
    """Valid = non-empty and free of control chars (plus '#' text guard)."""
    if not text or not code:
        return False
    if text.startswith("#"):
        return False
    return not any(ord(c) < 32 or ord(c) == 127 for c in text + code)


def parse_dict(path: Path) -> list[tuple[str, str]]:
    rows: list[tuple[str, str]] = []
    in_body = False
    for raw in path.read_text(encoding="utf-8").splitlines():
        if raw.strip() == "...":
            in_body = True
            continue
        if not in_body or not raw.strip() or raw.lstrip().startswith("#"):
            continue
        parts = raw.split("\t")
        if len(parts) < 2:
            continue
        rows.append((parts[0].strip(), parts[1].strip()))
    return rows


def build(source_dir: Path, base_path: Path) -> tuple[str, dict[str, int]]:
    stats = {
        "source_rows": 0,
        "invalid_skipped": 0,
        "exact_duplicates": 0,
        "base_exact_self_code_transferred": 0,
        "rows": 0,
        "distinct_texts": 0,
        "distinct_codes_exact": 0,
        "distinct_codes_lower": 0,
    }
    # Verbatim base words: no lowercasing. Suppression below is only for
    # an exact (w, w) pair whose w appears here exactly as written.
    base_words = set()
    for line in base_path.read_text(encoding="utf-8").splitlines():
        word = line.split("\t", 1)[0].strip()
        if word:
            base_words.add(word)

    lines: list[str] = []
    seen_pairs: set[tuple[str, str]] = set()
    digests: dict[str, str] = {}
    for filename in SOURCE_FILES:
        path = source_dir / filename
        digests[filename] = hashlib.sha256(path.read_bytes()).hexdigest()
        for text, code in parse_dict(path):
            stats["source_rows"] += 1
            if not is_valid(text, code):
                stats["invalid_skipped"] += 1
                continue
            if (text, code) in seen_pairs:
                stats["exact_duplicates"] += 1
                continue
            seen_pairs.add((text, code))
            if text == code and text in base_words:
                # english-frequency.tsv already carries this exact verbatim
                # (w, w) self-code pair. Exact comparison only: a lowercase
                # match (e.g. (AI, AI) vs base "ai") is NOT coverage.
                stats["base_exact_self_code_transferred"] += 1
                continue
            lines.append(f"{text}\t{code}")
    stats["rows"] = len(lines)
    stats["distinct_texts"] = len({l.split("\t")[0] for l in lines})
    stats["distinct_codes_exact"] = len({l.split("\t")[1] for l in lines})
    stats["distinct_codes_lower"] = len({l.split("\t")[1].lower() for l in lines})

    header = [
        "# English melt supplement: verbatim entries from rime-ice",
        "# melt_en / melt_en_ext not carried verbatim by english-frequency.tsv.",
        "# License: GPL-3.0 (rime-ice, including melt_eng; see the",
        "# 'rime-ice (including melt_eng)' entry in android-licenses.json).",
        "# Kept separate from english-frequency.tsv (FrequencyWords, CC BY-SA 4.0).",
        f"# Source melt_en.dict.yaml sha256:{digests[SOURCE_FILES[0]]}",
        f"# Source melt_en_ext.dict.yaml sha256:{digests[SOURCE_FILES[1]]}",
        "# Format: text<TAB>code, both verbatim from source (original case kept",
        "# so the provider can rank exact-code matches above case-folded ones).",
        "# Regenerate: python3 scripts/build-english-melt-supplement.py SOURCE_DIRECTORY",
        f"# {stats['rows']} rows; {stats['distinct_texts']} distinct texts; "
        f"{stats['distinct_codes_exact']} distinct exact codes "
        f"({stats['distinct_codes_lower']} case-folded).",
    ]
    return "\n".join(header + lines) + "\n", stats


def resolve(path_text: str) -> Path:
    path = Path(path_text)
    return path if path.is_absolute() else REPO_ROOT / path


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("source_directory", type=Path)
    parser.add_argument("--base", default="assets/english-frequency.tsv")
    parser.add_argument("--output", default="assets/english-melt-supplement.tsv")
    parser.add_argument("--check", action="store_true", help="fail if --output is stale")
    args = parser.parse_args()

    source_dir = args.source_directory
    for filename in SOURCE_FILES:
        if not (source_dir / filename).is_file():
            print(f"missing source file: {source_dir / filename}", file=sys.stderr)
            return 2
    output_path = resolve(args.output)
    content, stats = build(source_dir, resolve(args.base))
    summary = ", ".join(f"{k}={v}" for k, v in stats.items())
    if args.check:
        if not output_path.is_file() or output_path.read_text(encoding="utf-8") != content:
            print(f"stale supplement asset: {output_path} ({summary})", file=sys.stderr)
            return 1
        print(f"supplement asset is current: {output_path} ({summary})")
        return 0
    output_path.write_text(content, encoding="utf-8")
    print(f"wrote {output_path} ({summary})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
