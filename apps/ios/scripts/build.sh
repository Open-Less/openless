#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PLATFORM="${1:-simulator}"
CONFIG="${2:-Debug}"
SIGNING="${3:-unsigned}"
case "$PLATFORM" in
  simulator) SDK=iphonesimulator; DESTINATION='generic/platform=iOS Simulator';;
  device) SDK=iphoneos; DESTINATION='generic/platform=iOS';;
  *) echo 'Usage: scripts/build.sh simulator|device Debug|Personal|Release|AppStore [unsigned|signed]' >&2; exit 2;;
esac
SCHEME=OpenLess
DERIVED="${OPENLESS_DERIVED_DATA:-$ROOT/DerivedData}"
APP="$DERIVED/Build/Products/$CONFIG-$SDK/OpenLess.app"
PRODUCT_CHECK=("$APP")
if [ "$CONFIG" = AppStore ]; then
  SCHEME=OpenLessAppStore
  PRODUCT_CHECK+=(--app-store)
fi
for library in libOpenLessCore.a libOpenLessRime.a; do
  [ -f "$ROOT/Frameworks/$PLATFORM/$library" ] || { echo "Missing $library: run scripts/build-core.sh and scripts/build-rime.sh." >&2; exit 1; }
done
python3 "$ROOT/scripts/validate-deployment.py" "$ROOT/Frameworks/$PLATFORM/libOpenLessCore.a" "$ROOT/Frameworks/$PLATFORM/libOpenLessRime.a"
[ -f "$ROOT/Resources/Rime/build/pinyin_simp.table.bin" ] || { echo 'Build the Rime data with scripts/build-rime.sh host.' >&2; exit 1; }
[ -f "$ROOT/Resources/Rime/pinyin_simp.dict.yaml" ] && [ -f "$ROOT/Resources/Prediction/lexicon.sqlite3" ] && [ -f "$ROOT/Resources/Prediction/manifest.json" ] || {
  echo 'Build the Rime dictionary and offline predictions with scripts/build-predictions.py.' >&2
  exit 1
}
GENERATOR="$(bash "$ROOT/scripts/resolve-xcodegen.sh")"
(cd "$ROOT"; "$GENERATOR" generate)
SIGN=(CODE_SIGNING_ALLOWED=NO)
VALIDATE_UNSIGNED=0
if [ "$SIGNING" = signed ]; then
  [ "$PLATFORM" = device ] || { echo 'Signing is only needed for the device build.' >&2; exit 2; }
  [ -f "$ROOT/Config/Local.xcconfig" ] || { echo 'Copy Config/Local.xcconfig.example and configure your own team and App Group.' >&2; exit 1; }
  if grep -Eq 'YOUR_TEAM_ID|yourname' "$ROOT/Config/Local.xcconfig"; then
    echo 'Replace the example identifiers before requesting provisioning.' >&2; exit 1
  fi
  SIGN=(-allowProvisioningUpdates)
elif [ "$SIGNING" != unsigned ]; then
  echo 'Expected unsigned or signed.' >&2; exit 2
elif [ "$PLATFORM" = simulator ]; then
  # Simulator App Groups still need Xcode's embedded simulated entitlements.
  SIGN=(CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM=)
else
  VALIDATE_UNSIGNED=1
fi
xcodebuild -project "$ROOT/OpenLess.xcodeproj" -scheme "$SCHEME" -configuration "$CONFIG" \
  -sdk "$SDK" -destination "$DESTINATION" -derivedDataPath "$DERIVED" -jobs "${OPENLESS_BUILD_JOBS:-4}" \
  ARCHS=arm64 ONLY_ACTIVE_ARCH=YES "${SIGN[@]}" build
if [ "$VALIDATE_UNSIGNED" = 1 ]; then
  PRODUCT_CHECK+=(--unsigned-device)
fi
python3 "$ROOT/scripts/validate-product.py" "${PRODUCT_CHECK[@]}"
echo "Product: $APP"
if [ "$PLATFORM" = device ] && [ "$SIGNING" = unsigned ]; then echo 'Unsigned build: NOT installable on an iPhone.'; fi
