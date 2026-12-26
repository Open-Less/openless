#!/usr/bin/env bash
# Run only on an ephemeral Apple silicon runner with a fresh login and no installed OpenLess.
set -euo pipefail
artifact=${1:?downloaded package directory}
version=${2:?package version}
[[ "$(uname -m)" == arm64 ]]
[[ ! -e /tmp/com_openless_app_si.sock ]] || { echo "The test login is already in use" >&2; exit 1; }
dmg=$(find "$artifact" -type f -name "OpenLess_${version}_aarch64.dmg" -print)
test -f "$dmg"
shasum -a 256 "$dmg"
hdiutil verify "$dmg"
work=$(mktemp -d)
mount="$work/volume"
mkdir "$mount" "$work/home"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg"
trap 'hdiutil detach "$mount" >/dev/null' EXIT
app="$work/OpenLess.app"
ditto "$mount/OpenLess.app" "$app"
cmp "$mount/OpenLess.app/Contents/MacOS/openless" "$app/Contents/MacOS/openless"
codesign --verify --deep --strict --verbose=2 "$app"
lipo -verify_arch arm64 "$app/Contents/MacOS/openless"
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")" == com.openless.app ]]
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" == "$version" ]]
HOME="$work/home" python3 - "$app/Contents/MacOS/openless" <<'PY'
from pathlib import Path
import os
import sqlite3
import subprocess
import sys
import time

executable = sys.argv[1]
database = Path(os.environ["HOME"]) / "Library/Application Support/OpenLess/openless.sqlite3"
endpoint = Path("/tmp/com_openless_app_si.sock")
for turn in range(2):
    assert not endpoint.exists(), "unexpected existing single-instance endpoint"
    process = subprocess.Popen([executable], stdout=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 35
        while not (database.is_file() and endpoint.is_socket()):
            if process.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("Installed application did not reach its normal startup state")
            time.sleep(0.2)
        owner = endpoint.stat().st_ino
        time.sleep(2)
        for _ in range(5):
            subprocess.run([executable, "--cancel-dictation"], check=True, timeout=10)
            assert process.poll() is None, "the owning process exited during intent transfer"
            assert endpoint.stat().st_ino == owner, "intent replaced the owning instance"
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
    if endpoint.exists():
        assert endpoint.is_socket() and endpoint.stat().st_ino == owner
        endpoint.unlink()
    with sqlite3.connect(database.as_uri() + "?mode=ro", uri=True) as db:
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    print(f"PASS: installed DMG launch {turn + 1}, five single-instance cancellations, intact SQLite database")
PY
