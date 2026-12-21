#!/usr/bin/env python3
"""Static delivery boundaries; not a substitute for iPhone runtime tests."""
import hashlib
import json
import os
import plistlib
import re
import struct
import subprocess
from pathlib import Path

root = Path(__file__).resolve().parents[1]
def plist(name):
    with (root / "Config" / name).open("rb") as stream:
        return plistlib.load(stream)

project = (root / "project.yml").read_text()
assert 'IPHONEOS_DEPLOYMENT_TARGET: "16.0"' in project, "Keep the app and keyboard deployment floor at iOS 16"
spec = json.loads(subprocess.check_output(
    ["ruby", "-ryaml", "-rjson", "-e", "puts JSON.generate(YAML.load_file(ARGV.fetch(0)))", str(root / "project.yml")],
    text=True))
targets = spec["targets"]
global_floor = spec["settings"]["base"]["IPHONEOS_DEPLOYMENT_TARGET"]
assert spec["settings"]["base"]["TARGETED_DEVICE_FAMILY"] == "1,2", "Keep iPhone and iPad support"
for name in ["OpenLess", "OpenLessKeyboard"]:
    target = targets[name]
    assert str(target.get("deploymentTarget", global_floor)) == "16.0", f"{name} must retain iOS 16"
    assert str(target.get("settings", {}).get("base", {}).get("IPHONEOS_DEPLOYMENT_TARGET", global_floor)) == "16.0"
assert "OpenLessRecordingWidget" not in targets, "RecordingWidget has been removed in the no-jump dual-mode architecture"
assert "KeyboardKit" not in spec.get("packages", {}), "KeyboardKit dependency has been removed"
assert targets["OpenLessKeyboard"]["settings"]["base"].get("APPLICATION_EXTENSION_API_ONLY") is True, "Keyboard must remain extension-API-only"
for package in ["OpenLessShared", "LocalSpeech"]:
    assert ".iOS(.v16)" in (root / "Packages" / package / "Package.swift").read_text()
observation_import = re.compile(
    r"^[ \t]*(?:@\w+\s+)*(?:\w+\s+)?import\s+(?:\w+\s+)?Observation\b",
    re.MULTILINE,
)
for directory, subdirs, filenames in os.walk(root):
    subdirs[:] = [name for name in subdirs
                  if not name.startswith((".", "DerivedData")) and name not in {"Frameworks", "Artifacts", "target"}]
    for name in filenames:
        if name.endswith(".swift"):
            path = Path(directory) / name
            assert not observation_import.search(path.read_text()), f"iOS 17-only Observation import in {path.relative_to(root)}"
app = plist("App-Info.plist")
assert set(app["UISupportedInterfaceOrientations~ipad"]) == {
    "UIInterfaceOrientation" + orientation
    for orientation in ("Portrait", "PortraitUpsideDown", "LandscapeLeft", "LandscapeRight")
}
store = plist("AppStore-Info.plist")
keyboard = plist("Keyboard-Info.plist")
assert spec["configs"]["AppStore"] == "release"
store_config = (root / spec["configFiles"]["AppStore"]).read_text()
assert '#include "Base.xcconfig"' in store_config
assert re.search(r"^SWIFT_ACTIVE_COMPILATION_CONDITIONS = \$\(inherited\) OPENLESS_APPSTORE$", store_config, re.MULTILINE)
assert re.search(r"^GCC_PREPROCESSOR_DEFINITIONS = \$\(inherited\) OPENLESS_APPSTORE=1$", store_config, re.MULTILINE)
assert targets["OpenLess"]["settings"]["configs"]["AppStore"]["INFOPLIST_FILE"] == "Config/AppStore-Info.plist"
assert spec["schemes"]["OpenLessAppStore"]["archive"]["config"] == "AppStore"
assert spec["schemes"]["OpenLess"]["archive"]["config"] == "Release"
assert store == {key: value for key, value in app.items() if key != "UIBackgroundModes"}
assert "ITSAppUsesNonExemptEncryption" not in store, "Export declaration belongs in App Store Connect"
version = (root / "Config/Version.xcconfig").read_text()
assert re.search(r"^MARKETING_VERSION = \d+\.\d+\.\d+$", version, re.MULTILINE)
assert re.search(r"^CURRENT_PROJECT_VERSION = [1-9]\d*$", version, re.MULTILINE)
assert '#include "Version.xcconfig"' in (root / "Config/Base.xcconfig").read_text()
for metadata in [app, store, keyboard]:
    assert metadata["CFBundleShortVersionString"] == "$(MARKETING_VERSION)"
    assert metadata["CFBundleVersion"] == "$(CURRENT_PROJECT_VERSION)"
assert app["NSMicrophoneUsageDescription"]
assert app["UIBackgroundModes"] == ["audio"]
assert "NSSupportsLiveActivities" not in app, "Live Activities support must be removed with RecordingWidget"
extension = keyboard["NSExtension"]
assert extension["NSExtensionPointIdentifier"] == "com.apple.keyboard-service"
assert extension["NSExtensionAttributes"]["RequestsOpenAccess"] is True
assert keyboard.get("NSMicrophoneUsageDescription"), "Keyboard extension requires microphone description for Mode 1 WKWebView capture"
assert keyboard.get("NSSpeechRecognitionUsageDescription"), "Keyboard extension requires speech description for iOS 26 SpeechAnalyzer"
assert plist("App.entitlements")["com.apple.security.application-groups"] == plist("Keyboard.entitlements")["com.apple.security.application-groups"]
assert not (root / "RecordingWidget").exists(), "RecordingWidget source directory should be deleted"
for source_dir in [root / "Keyboard", root / "PlatformShared"]:
    for path in source_dir.rglob("*.swift"):
        text = path.read_text()
        assert all(item not in text for item in ["AVAudioEngine", "URLSession", "UIApplication.shared"]), f"Forbidden extension API in {path}"
ui_forbidden_re = re.compile(r"\b(?:sqlite3_|import\s+SQLite3?|Timer\.publish\(every:\s*1(?:\.0)?,|scheduledTimer\(withTimeInterval:\s*1(?:\.0)?,)")
for path in (root / "App" / "UI").rglob("*.swift"):
    text = path.read_text()
    assert not ui_forbidden_re.search(text), f"UI/Core boundary or 1Hz idle timer violation in {path.relative_to(root)}"
brand = root / "Resources/Brand.xcassets/OpenLessBrand.imageset/OpenLessBrand.png"
# The in-product mark must be transparent; SpringBoard uses a separate opaque tile.
subprocess.run(["swift", "-e", r"""
import Foundation
import ImageIO
import CoreGraphics
let path = CommandLine.arguments.last!
let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil)!
let image = CGImageSourceCreateImageAtIndex(source, 0, nil)!
let context = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
  bytesPerRow: image.width * 4, space: CGColorSpaceCreateDeviceRGB(),
  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
let bytes = context.data!.assumingMemoryBound(to: UInt8.self)
let count = image.width * image.height
let transparent = (0..<count).filter { bytes[$0 * 4 + 3] == 0 }.count
precondition(transparent > count / 2 && transparent < count, "Brand must retain its mark on actual transparency")
precondition(bytes[((image.height / 2) * image.width + image.width / 2) * 4 + 3] == 0, "The mark interior must be transparent")
""", str(brand)], check=True)
icon = (root / "Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png").read_bytes()
assert icon[:8] == b"\x89PNG\r\n\x1a\n"
width, height, depth, color_type, *_ = struct.unpack(">IIBBBBB", icon[16:29])
assert (width, height, depth, color_type) == (1024, 1024, 8, 2), "iOS app icon must be opaque 1024px RGB"
offset = 8
while offset < len(icon):
    length = struct.unpack(">I", icon[offset:offset + 4])[0]
    assert icon[offset + 4:offset + 8] != b"tRNS", "App icons cannot contain a transparency chunk"
    offset += length + 12
assert (root / "Resources/Rime/build/pinyin_simp.table.bin").is_file(), "Build licensed Rime assets first"
# The SQLite header depends on the build host's SQLite version. Pair the
# generated manifest with the actual lexicon instead of a source-tree hash.
predictions = root / "Resources/Prediction"
manifest = json.loads((predictions / "manifest.json").read_text())
lexicon = predictions / "lexicon.sqlite3"
assert hashlib.sha256(lexicon.read_bytes()).hexdigest() == manifest["database_sha256"], "Rebuild the offline prediction lexicon and manifest together"
assert not (root / "Config/Local.xcconfig").exists() or "YOUR_TEAM_ID" not in (root / "Config/Local.xcconfig").read_text()
print("App/keyboard iOS 16, AppStore configuration, voice privacy, transparent brand and App Groups boundaries passed.")
