#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
binary=${1:?Pass the path to the compiled openless binary}
out=${2:?Pass an output directory}
name=${OPENLESS_APP_DIR_NAME:-OpenLess}
id=${OPENLESS_BUNDLE_ID:-com.openless.app}
version=$(cat ../../VERSION)
bundle="$out/$name.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp ../../shared/assets/desktop/icon.icns "$bundle/Contents/Resources/icon.icns"
install -m755 "$binary" "$bundle/Contents/MacOS/openless"
python3 - "$bundle" "$id" "$name" "$version" <<'PY'
import plistlib, sys
from pathlib import Path
bundle, identifier, product, version = sys.argv[1:]
info = plistlib.load(open('../../platforms/macos/Info.plist','rb'))
info.update(CFBundleName=product, CFBundleDisplayName=product, CFBundleIdentifier=identifier,
            CFBundleExecutable='openless', CFBundleIconFile='icon.icns', CFBundlePackageType='APPL',
            CFBundleVersion=version.split('-')[0], CFBundleShortVersionString=version,
            NSHighResolutionCapable=True, NSPrincipalClass='NSApplication', LSMinimumSystemVersion='14.0')
with (Path(bundle)/'Contents/Info.plist').open('wb') as out:
    plistlib.dump(info,out)
PY
codesign --force --sign "${OPENLESS_SIGN_IDENTITY:--}" "$bundle"
codesign --verify --strict "$bundle"
echo "$bundle"
