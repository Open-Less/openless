#!/usr/bin/env python3
"""Check the exact imported sources, optionally comparing with pinned release archives."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import tarfile
import urllib.request

VENDOR = Path(__file__).resolve().parents[1] / "vendor"
LOCK = VENDOR / "sources.lock.json"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def source_tree(root):
    result = {}
    for path in sorted(root.rglob("*")):
        relative = path.relative_to(root)
        if any(part in {".git", "target", ".DS_Store"} for part in relative.parts):
            continue
        if path.is_symlink():
            raise ValueError(f"unexpected symlink in {path}")
        if path.is_file():
            result[relative.as_posix()] = digest(path.read_bytes())
    return digest(json.dumps(result, sort_keys=True, separators=(",", ":")).encode())


def verify_archive(entry):
    name = entry["package"]
    if "version" in entry:
        url = f"https://static.crates.io/crates/{name}/{name}-{entry['version']}.crate"
    else:
        url = f"https://codeload.github.com/{entry['github'].split('github.com/')[1]}/tar.gz/{entry['git']}"
    with urllib.request.urlopen(url, timeout=90) as response:
        raw = response.read(32 * 1024 * 1024)
    if digest(raw) != entry["archiveSha256"]:
        raise ValueError(f"{name}: upstream archive checksum mismatch")
    with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
        files = {item.name.split("/", 1)[-1]: item for item in archive if item.isfile()}
        if "version" in entry:
            info = json.load(archive.extractfile(files[".cargo_vcs_info.json"]))
            if info["git"]["sha1"] != entry["git"] or info["path_in_vcs"] != entry["path"]:
                raise ValueError(f"{name}: published revision does not match the source lock")
        # The shipped subset may omit upstream development files. Every shipped
        # file differing from the published archive must be listed explicitly.
        changes = []
        for path in (VENDOR / name).rglob("*"):
            if not path.is_file() or path.name == ".DS_Store":
                continue
            relative = path.relative_to(VENDOR / name).as_posix()
            if relative not in files or path.read_bytes().replace(b"\r\n", b"\n") != (
                    archive.extractfile(files[relative]).read().replace(b"\r\n", b"\n")):
                changes.append(relative)
        if sorted(changes) != sorted(entry["patches"]):
            raise ValueError(f"{name}: upstream differences {sorted(changes)}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--upstream", action="store_true", help="download and verify the original archives")
    args = parser.parse_args()
    sources = json.loads(LOCK.read_text(encoding="utf8"))
    installed = {path.name for path in VENDOR.iterdir() if path.is_dir()}
    if installed != {entry["package"] for entry in sources} or len(sources) != len(installed):
        raise ValueError("vendor/ directories and source lock must match exactly")
    for entry in sources:
        name = entry["package"]
        if not re.fullmatch(r"https://github\.com/[\w.-]+/[\w.-]+", entry["github"]):
            raise ValueError(f"{name}: missing GitHub repository")
        if not re.fullmatch("[a-f0-9]{40}", entry["git"]) or not re.fullmatch("[a-f0-9]{64}", entry["archiveSha256"]):
            raise ValueError(f"{name}: invalid immutable source pin")
        actual = source_tree(VENDOR / name)
        if actual != entry["treeSha256"]:
            raise ValueError(f"{name}: local files changed, review the patch before updating the source lock ({actual})")
        if args.upstream:
            verify_archive(entry)
    print(f"Verified {len(sources)} pinned source trees" + (" and archives" if args.upstream else ""))


if __name__ == "__main__":
    main()
