#!/usr/bin/env python3
"""Run the desktop recorder tests, or use --check to type-check without linking."""
from pathlib import Path
import subprocess
import sys


def main(args: list[str]) -> int:
    check = "--check" in args
    if check:
        args.remove("--check")
    else:
        args.insert(args.index("--") if "--" in args else len(args), "recorder::")
    command = ["check", "--tests"] if check else ["test"]
    return subprocess.call(
        ["cargo", *command, "--locked", "-p", "openless-desktop", "--bin", "openless", *args],
        cwd=Path(__file__).resolve().parents[1],
    )


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
