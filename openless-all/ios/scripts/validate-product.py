#!/usr/bin/env python3
"""Validate the unsigned iOS host and its embedded keyboard."""
import argparse
from pathlib import Path
import plistlib
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--unsigned-device", type=Path, required=True)
app = parser.parse_args().unsigned_device
keyboard = app / "PlugIns/OpenLessKeyboard.appex"


def info(bundle):
    with (bundle / "Info.plist").open("rb") as stream:
        metadata = plistlib.load(stream)
    executable = bundle / metadata["CFBundleExecutable"]
    arches = subprocess.check_output(["xcrun", "lipo", "-archs", executable], text=True).split()
    if arches != ["arm64"] or metadata.get("CFBundleSupportedPlatforms") != ["iPhoneOS"]:
        parser.error(f"Expected an arm64 device executable: {executable}")
    if metadata.get("MinimumOSVersion") != "26.0":
        parser.error(f"Expected iOS 26.0 deployment target: {bundle}")
    signature = subprocess.run(["codesign", "-d", bundle], capture_output=True, text=True)
    if signature.returncode == 0 or "code object is not signed at all" not in signature.stderr:
        parser.error(f"Expected an unsigned bundle: {bundle}")
    if (bundle / "embedded.mobileprovision").exists():
        parser.error(f"Unexpected provisioning profile: {bundle}")
    return metadata


host = info(app)
extension = info(keyboard)
if extension["CFBundleIdentifier"] != host["CFBundleIdentifier"] + ".keyboard":
    parser.error("Unexpected keyboard bundle identifier")
if extension["NSExtension"]["NSExtensionPointIdentifier"] != "com.apple.keyboard-service":
    parser.error("Embedded extension is not an iOS keyboard")
for resource in ["Rime/build/pinyin_simp.table.bin", "Prediction/lexicon.sqlite3"]:
    if not (keyboard / resource).is_file():
        parser.error(f"Missing keyboard resource: {resource}")
print(f"Verified unsigned arm64 host and keyboard: {host['CFBundleIdentifier']}")
