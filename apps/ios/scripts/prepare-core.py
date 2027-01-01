#!/usr/bin/env python3
"""Verify shared upstream openless-core and iOS CoreHost layout (zero offline patches)."""
from pathlib import Path
import sys


IOS = Path(__file__).resolve().parents[1]
REPO = IOS.parents[1]
CORE = REPO / "crates/core"
HOST = REPO / "platforms/ios-host"

REQUIRED_FILES = [
    CORE / "Cargo.toml",
    REPO / "platforms/shared/src/ios.rs",
    REPO / "crates/application/src/filesystem.rs",
    REPO / "crates/adapters-storage/src/filesystem.rs",
    HOST / "Cargo.toml",
    HOST / "include/OpenLessCore.h",
    HOST / "src/lib.rs",
]


def main() -> int:
    missing = [str(path) for path in REQUIRED_FILES if not path.is_file()]
    if missing:
        print("Missing required OpenLess iOS CoreHost / openless-core files:", file=sys.stderr)
        for item in missing:
            print(f"  - {item}", file=sys.stderr)
        return 1

    legacy_patch_dir = HOST / "Patches"
    if legacy_patch_dir.exists():
        print(
            f"Legacy offline patch directory must not exist: {legacy_patch_dir}",
            file=sys.stderr,
        )
        return 1

    print(f"Verified direct upstream openless-core ({CORE}) and iOS CoreHost ({HOST}).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
