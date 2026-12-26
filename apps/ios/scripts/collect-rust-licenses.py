#!/usr/bin/env python3
"""Bundle attribution from resolved non-dev crates; never include machine paths."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

ALLOC_STDLIB_LICENSE_SHA256 = (
    "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae"
)
LICENSE_PREFIXES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")
MAX_LICENSE_BYTES = 256 * 1024


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Bundle iOS Rust third-party license attributions from cargo tree."
    )
    parser.add_argument(
        "--offline",
        action="store_true",
        help="Pass --offline to Cargo (CARGO_NET_OFFLINE is always respected).",
    )
    parser.add_argument(
        "--target",
        default="aarch64-apple-ios",
        help="Rust target triple for openless-ios-host (default: aarch64-apple-ios).",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Override output directory (default: apps/ios/Resources/Licenses/Rust).",
    )
    return parser.parse_args(argv)


def resolve_node_binary():
    node = os.environ.get("NODE") or shutil.which("node")
    if not node:
        raise RuntimeError(
            "Node.js (`node`) is required to run scripts/rust-deps.mjs"
        )
    return node


def resolve_ios_packages(root: Path, target: str, offline: bool):
    repo_root = root.parents[1]
    resolver = repo_root / "scripts/rust-deps.mjs"
    if not resolver.is_file():
        raise RuntimeError(f"Missing shared dependency resolver: {resolver}")

    cmd = [
        resolve_node_binary(),
        str(resolver),
        "--manifest-path",
        str(repo_root / "platforms/ios-host/Cargo.toml"),
        "--package",
        "openless-ios-host",
        "--target",
        target,
        "--edges",
        "normal,build",
        "--include-manifest-paths",
        "--cargo-command",
        json.dumps(["rustup", "run", "1.99.0", "cargo"]),
    ]
    if offline:
        cmd.append("--offline")
    output = subprocess.check_output(cmd, text=True)
    data = json.loads(output)
    return data["packages"]


def main(argv=None):
    args = parse_args(argv if argv is not None else sys.argv[1:])
    root = Path(__file__).resolve().parents[1]
    licenses_root = root / "Resources/Licenses"
    subprocess.run([sys.executable, str(root / "scripts/prepare-core.py")], check=True)

    packages = sorted(
        resolve_ios_packages(root, target=args.target, offline=args.offline),
        key=lambda item: (item["name"], item["version"], item["source_key"]),
    )
    name_version_counts = Counter(
        (package["name"], package["version"]) for package in packages
    )

    output = args.output.resolve() if args.output is not None else (licenses_root / "Rust")
    output.mkdir(parents=True, exist_ok=True)
    openless_license = licenses_root / "OpenLess-LICENSE.txt"
    openless_license_sha256 = hashlib.sha256(openless_license.read_bytes()).hexdigest()

    manifest = []
    for package in packages:
        directory = Path(package["manifest_path"]).parent
        key_prefix = f"{package['name']}-{package['version']}"
        if name_version_counts[(package["name"], package["version"])] > 1:
            source_tag = hashlib.sha256(package["source_key"].encode("utf-8")).hexdigest()[:8]
            key_prefix = f"{key_prefix}-{source_tag}"

        files = []
        # Only first-party workspace code is covered by the root license.
        if (
            package["source_key"].startswith(("path:crates/", "path:platforms/"))
            and package["name"].startswith("openless-")
            and package["license"] == "AGPL-3.0-only"
            and not package.get("license_file")
        ):
            files = [{"file": "../OpenLess-LICENSE.txt", "sha256": openless_license_sha256}]
        else:
            sources = []
            seen_sources = set()
            for source in sorted(directory.iterdir(), key=lambda p: p.name):
                if not source.is_file() or source.stat().st_size > MAX_LICENSE_BYTES:
                    continue
                if not source.name.upper().startswith(LICENSE_PREFIXES):
                    continue
                resolved_source = source.resolve()
                seen_sources.add(resolved_source)
                sources.append(source)
            declared = package.get("license_file")
            if declared:
                declared_path = (directory / declared).resolve()
                if not declared_path.is_file():
                    raise SystemExit(
                        f"Declared license_file missing for {package['name']} {package['version']}: {declared}"
                    )
                if (
                    declared_path not in seen_sources
                    and declared_path.stat().st_size <= MAX_LICENSE_BYTES
                ):
                    sources.append(declared_path)

            for source in sources:
                name = f"{key_prefix}-{source.name}.txt"
                data = source.read_bytes()
                (output / name).write_bytes(data)
                files.append({"file": name, "sha256": hashlib.sha256(data).hexdigest()})

        if not files and package["name"] == "alloc-stdlib" and package["version"] == "0.2.4":
            # This subcrate omits the repository-level LICENSE. Its sibling ships
            # the identical text from dropbox/rust-alloc-no-stdlib@ae42d22078b98549e987d2f03d12df7b984fde47.
            files = [
                file
                for entry in manifest
                if entry["name"] == "alloc-no-stdlib"
                and entry["repository"] == package["repository"]
                for file in entry["files"]
                if file["sha256"] == ALLOC_STDLIB_LICENSE_SHA256
            ]

        if not files:
            license_ids = re.split(r" (?:AND|OR) ", package["license"] or "")
            standards = [licenses_root / f"SPDX-{identifier}.txt" for identifier in license_ids]
            if all(standard.is_file() for standard in standards):
                # Some upstream crates declare a license but omit its standalone file.
                # Preserve their metadata alongside the corresponding standard text.
                vcs = directory / ".cargo_vcs_info.json"
                revision = json.loads(vcs.read_text())["git"]["sha1"] if vcs.is_file() else None
                name = f"{key_prefix}-UPSTREAM-NOTICE.txt"
                notice = (
                    f"Package: {package['name']} {package['version']}\n"
                    f"Declared license: {package['license']}\n"
                    f"Authors: {', '.join(package['authors'])}\n"
                    f"Repository: {package['repository'] or 'Not supplied by upstream'}\n"
                    f"Source revision: {revision or 'Not supplied by upstream'}\n\n"
                    "The upstream crate declares this license without bundling a standalone license file.\n"
                    "Standard license text: SPDX license-list-data v3.27.0.\n\n"
                    + "\n\n".join(standard.read_text() for standard in standards)
                ).encode("utf-8")
                (output / name).write_bytes(notice)
                files = [
                    {
                        "file": name,
                        "sha256": hashlib.sha256(notice).hexdigest(),
                        "source": "upstream package metadata and SPDX standard text",
                    }
                ]

        manifest.append(
            {
                "name": package["name"],
                "version": package["version"],
                "license": package["license"],
                "repository": package["repository"],
                "files": files,
            }
        )

    (output / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    retained = {entry["file"] for package in manifest for entry in package["files"]}
    for path in output.glob("*.txt"):
        if path.name not in retained:
            path.unlink()
    print("Bundled attribution for", len(manifest), "resolved non-dev Rust packages.")
    missing = [item["name"] for item in manifest if not item["files"]]
    if missing:
        raise SystemExit("Missing license text for: " + ", ".join(missing))


if __name__ == "__main__":
    main()
