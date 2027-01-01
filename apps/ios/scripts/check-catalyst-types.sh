#!/bin/bash
set -euo pipefail

IOS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$IOS_DIR"

if ! command -v xcrun >/dev/null 2>&1; then
  echo "Swift type checking requires Xcode or the macOS Command Line Tools." >&2
  exit 1
fi

case "${1:-}" in
  '') SDK_NAME=macosx; TARGET_SUFFIX=-macabi; PLATFORM='Mac Catalyst' ;;
  --device) SDK_NAME=iphoneos; TARGET_SUFFIX=''; PLATFORM='iOS device' ;;
  *) echo "Usage: $0 [--device]" >&2; exit 2 ;;
esac
SWIFTC="$(xcrun --sdk "$SDK_NAME" --find swiftc)"
SDK="$(xcrun --sdk "$SDK_NAME" --show-sdk-path)"
IOS_VERSION="$(awk '/^[[:space:]]+IPHONEOS_DEPLOYMENT_TARGET: / { gsub(/"/, "", $2); print $2; exit }' project.yml)"
if [[ -z "$IOS_VERSION" ]]; then
  echo "Could not read IPHONEOS_DEPLOYMENT_TARGET from project.yml." >&2
  exit 1
fi

CHECK_DIR="$(mktemp -d -t openless-swift-types)"
trap 'rm -rf "$CHECK_DIR"' EXIT

# Import the same ObjC bridge header as SwiftPM without building or linking the package.
NATIVE_BRIDGE="$IOS_DIR/Packages/OpenLessShared/Sources/OpenLessNativeBridge/include/OpenLessNativeBridge.h"
MODULE_MAP="$CHECK_DIR/OpenLessNativeBridge.modulemap"
printf 'module OpenLessNativeBridge { header "%s" export * }\n' "$NATIVE_BRIDGE" > "$MODULE_MAP"

SWIFT_FLAGS=(
  -target "arm64-apple-ios${IOS_VERSION}${TARGET_SUFFIX}" -sdk "$SDK"
  -swift-version 6 -strict-concurrency=complete
  -module-cache-path "$CHECK_DIR/ModuleCache"
)
IMPORTS=(
  -I "$CHECK_DIR" -I Packages/OpenLessShared/Sources/CSQLite
  -Xcc "-fmodule-map-file=$MODULE_MAP"
)
APP_FLAGS=(
  -typecheck -whole-module-optimization -default-isolation MainActor
  -enable-upcoming-feature NonisolatedNonsendingByDefault
)

if [[ "$SDK_NAME" == iphoneos ]]; then
  # Match the app and extension's approachable-concurrency settings in Xcode.
  APP_FLAGS+=(-enable-upcoming-feature InferIsolatedConformances)
  # Base.xcconfig selects these UIKit declarations by SDK, not Swift version.
  SDK_VERSION="$(xcrun --sdk "$SDK_NAME" --show-sdk-version)"
  if [[ "$SDK_VERSION" == 27.0* ]]; then
    APP_FLAGS+=(-D OPENLESS_PRE_DUO_SDK)
  fi
else
  SWIFT_FLAGS+=(-warnings-as-errors)
fi

echo "Checking $PLATFORM types for iOS $IOS_VERSION using $SDK"
HAS_UIKIT=true
if ! printf 'import UIKit\n' | "$SWIFTC" "${SWIFT_FLAGS[@]}" -typecheck - > "$CHECK_DIR/UIKit.log" 2>&1; then
  if [[ "$SDK_NAME" == iphoneos || $(< "$CHECK_DIR/UIKit.log") != *"no such module 'UIKit'"* ]]; then
    cat "$CHECK_DIR/UIKit.log" >&2
    exit 1
  fi
  HAS_UIKIT=false
  echo "This SDK omits Catalyst UIKit. Checking App services, audio and speech, and keyboard voice and prediction source subsets."
fi

echo "Checking OpenLessShared"
"$SWIFTC" "${SWIFT_FLAGS[@]}" "${IMPORTS[@]}" -emit-module -module-name OpenLessShared \
  -emit-module-path "$CHECK_DIR/OpenLessShared.swiftmodule" Packages/OpenLessShared/Sources/OpenLessShared/*.swift

# Import the pinned header directly so canImport(SherpaOnnxC) covers
# the native fallback too. No iOS library is linked into the Mac process.
SHERPA_SLICE="$IOS_DIR/Packages/LocalSpeech/Frameworks/sherpa-onnx.xcframework/ios-arm64"
if [[ -d "$SHERPA_SLICE" ]]; then
  SWIFT_FLAGS+=(-F "$SHERPA_SLICE")
  printf 'import SherpaOnnxC\nlet _ = SherpaOnnxCreateOfflineRecognizer\n' \
    | "$SWIFTC" "${SWIFT_FLAGS[@]}" -typecheck -
  echo "Checking LocalSpeech including the Sherpa-ONNX C interface"
elif [[ "$SDK_NAME" == iphoneos ]]; then
  echo "Device type checking requires the bootstrapped Sherpa-ONNX headers." >&2
  exit 1
else
  echo "Checking LocalSpeech without Sherpa-ONNX. Run scripts/bootstrap-local-speech.sh for native headers."
fi
"$SWIFTC" "${SWIFT_FLAGS[@]}" -emit-module -module-name LocalSpeech \
  -emit-module-path "$CHECK_DIR/LocalSpeech.swiftmodule" Packages/LocalSpeech/Sources/LocalSpeech/*.swift

if [[ "$HAS_UIKIT" == true ]]; then
  APP_SOURCES=()
  while IFS= read -r -d '' source; do
    APP_SOURCES+=("$source")
  done < <(find App PlatformShared -type f -name '*.swift' -print0)

  KEYBOARD_SOURCES=()
  while IFS= read -r -d '' source; do
    KEYBOARD_SOURCES+=("$source")
  done < <(find Keyboard PlatformShared RimeBridge -type f -name '*.swift' -print0)
else
  # These files form complete source groups without the UIKit app shell or PiP.
  # The keyboard coordinator, recognizer and SQLite prediction engine use no ObjC bridge.
  APP_SOURCES=(
    App/AccountSettingsDTO.swift
    App/Application/{AccountSyncUseCase,ApplicationPorts,ContentLibraryUseCase,ProviderConfigUseCase}.swift
    App/Adapters/*.swift
    App/Application/{CoreHostEventDispatcher,VoiceSessionUseCase,StagedAudioRecovery}.swift
    App/{CoreBridge,DeveloperSettings,HistoryAudioPlayer,HistoryModels,KeyboardCapabilityProjection}.swift
    App/{StyleArchiveImport,StyleModels,VocabularyBridge,VocabularyModels}.swift
    App/Domain/*.swift
    App/Speech/*.swift
    App/Voice/{AppleAudioSessionDriver,OnDemandAudioController,PiPLockRecovery}.swift
    PlatformShared/{SharedContainer,SystemPermissions}.swift
  )
  KEYBOARD_SOURCES=(
    Keyboard/Application/KeyboardVoiceCoordinator.swift
    Keyboard/KeyboardPredictionEngine.swift
    Keyboard/Voice/KeyboardOnDeviceTranscriber.swift
    PlatformShared/{SharedContainer,SystemPermissions}.swift
  )
fi

check_keyboard() {
  "$SWIFTC" "${SWIFT_FLAGS[@]}" "${IMPORTS[@]}" "${APP_FLAGS[@]}" \
    -application-extension -module-name OpenLessKeyboard "$@" "${KEYBOARD_SOURCES[@]}"
}

echo "Checking OpenLess (${#APP_SOURCES[@]} Swift files)"
status=0
if [[ "$SDK_NAME" == iphoneos ]]; then
  "$SWIFTC" "${SWIFT_FLAGS[@]}" "${IMPORTS[@]}" "${APP_FLAGS[@]:1}" \
    -emit-module -enable-testing -emit-module-path "$CHECK_DIR/OpenLess.swiftmodule" \
    -D OPENLESS_HOST_APP -module-name OpenLess -import-objc-header App/BridgingHeader.h "${APP_SOURCES[@]}" || status=1
  if [[ "$status" == 0 ]]; then
    echo "Checking OpenLessAppTests"
    PLATFORM_DIR="$(xcrun --sdk iphoneos --show-sdk-platform-path)"
    TESTING_PLUGINS="$(dirname "$SWIFTC")/../lib/swift/host/plugins/testing"
    "$SWIFTC" -target arm64-apple-ios17.0 "${SWIFT_FLAGS[@]:2}" "${IMPORTS[@]}" "${APP_FLAGS[@]}" \
      -F "$PLATFORM_DIR/Developer/Library/Frameworks" -I "$PLATFORM_DIR/Developer/usr/lib" -plugin-path "$TESTING_PLUGINS" \
      -module-name OpenLessAppTests AppTests/*.swift \
      Packages/OpenLessShared/Tests/OpenLessSharedTests/MemoryDefaults.swift \
      Keyboard/TranslationArcView.swift \
      Keyboard/Application/KeyboardVoiceCoordinator.swift || status=1
  fi
else
  "$SWIFTC" "${SWIFT_FLAGS[@]}" "${IMPORTS[@]}" "${APP_FLAGS[@]}" \
    -D OPENLESS_HOST_APP -module-name OpenLess -import-objc-header App/BridgingHeader.h "${APP_SOURCES[@]}" || status=1
fi

echo "Checking OpenLessKeyboard (${#KEYBOARD_SOURCES[@]} Swift files)"
if [[ "$HAS_UIKIT" == true ]]; then
  check_keyboard -import-objc-header Keyboard/BridgingHeader.h || status=1
else
  check_keyboard || status=1
fi

if [[ "$status" != 0 ]]; then
  exit "$status"
fi

if [[ "$HAS_UIKIT" == true ]]; then
  echo "$PLATFORM type checking passed for OpenLess and OpenLessKeyboard."
else
  echo "Mac Catalyst type checking passed for the listed App and keyboard subsets. UIKit, PiP and keyboard extension bridging need the full SDK."
fi
