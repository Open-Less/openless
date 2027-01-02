#!/bin/bash
set -euo pipefail

packaging=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/openless-bundle-test.XXXXXXXX")
mount="$scratch/mounted"
attached=false
cleanup() {
    if $attached; then
        hdiutil detach "$mount" >/dev/null
    fi
    rm -rf "$scratch"
}
trap cleanup EXIT
app="$scratch/OpenLess.app"
APPLE_SIGNING_IDENTITY=- "$packaging/bundle.sh" /bin/echo "$packaging/OpenLess.icns" 2.0.5-Beta.5 "$app"
codesign --verify --deep --strict "$app"
python3 -B - "$app" <<'PY'
import json
from pathlib import Path
import plistlib
import subprocess
import sys
import wave

app = Path(sys.argv[1])
resources = app / "Contents/Resources"
with (app / "Contents/Info.plist").open("rb") as source:
    info = plistlib.load(source)
assert info["CFBundleIdentifier"] == "com.openless.app", info
assert info["CFBundleShortVersionString"] == "2.0.5", info
assert info["CFBundleVersion"] == "247", info
assert info["LSMinimumSystemVersion"] == "14.0", info
assert subprocess.check_output([app / "Contents/MacOS" / info["CFBundleExecutable"], "fixture"]) == b"fixture\n"
for clip, seconds in {"shortcut": 14.750, "advanced": 31.467, "materials": 77.450}.items():
    audio = resources / "guide" / f"{clip}.wav"
    with wave.open(str(audio), "rb") as track:
        frames = track.getnframes()
        duration = frames / track.getframerate()
        assert track.getnchannels() > 0 and track.getsampwidth() > 0, clip
        assert abs(duration - seconds) < 0.1, (clip, duration)
        assert len(set(track.readframes(frames))) > 1, clip
    subprocess.run(["afinfo", audio], check=True)
assert json.loads((resources / "version.json").read_text())["version"] == "2.0.5-Beta.5"
role = (resources / "prompts" / "speech_role.md").read_text()
fidelity = (resources / "prompts" / "spoken_fidelity.md").read_text()
assert "<speech>" in role and "上下文" in fidelity
assert "Microsoft Corporation" in (resources / "licenses" / "onnxruntime-LICENSE.txt").read_text()
assert "Apache License" in (resources / "licenses" / "sherpa-onnx-LICENSE.txt").read_text()
notice = (resources / "licenses" / "LICENSE-OpenH264-Rust").read_text()
assert "Ralf Biedert" in notice and "Redistributions in binary form" in notice
print("Verified signed fixture identity, startup, release metadata, prompts, notices, and all three guide sidecars.")
PY

dmg="$scratch/OpenLess.dmg"
"$packaging/dmg.sh" "$app" "$dmg"
mkdir "$mount"
hdiutil attach "$dmg" -readonly -nobrowse -noautoopen -mountpoint "$mount"
attached=true
codesign --verify --deep --strict "$mount/OpenLess.app"
diff -qr "$app" "$mount/OpenLess.app"
[[ $(readlink "$mount/Applications") == /Applications ]]
echo "Verified the same signed contents and Applications link on the read-only disk image."
