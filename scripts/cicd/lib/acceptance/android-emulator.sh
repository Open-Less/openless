#!/usr/bin/env bash
set -euo pipefail

MODE="${1:-run}"
ANDROID_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../openless-all/android" && pwd)"
IMAGE_DIR="$ANDROID_HOME/system-images/android-35/google_apis/x86_64"

validate_emulator() {
  local version
  if version=$("$1" -version 2>&1) && grep -Fq 'build_id 16555280' <<< "$version"; then
    return 0
  fi
  printf '%s\n' "$version" >&2
  return 1
}

validate_image() {
  [ -s "$IMAGE_DIR/system.img" ] && [ -s "$IMAGE_DIR/package.xml" ]
}

register_emulator() {
  if [ ! -s "$ANDROID_HOME/emulator/package.xml" ]; then
    python3 - "$ANDROID_HOME/emulator" << 'PY'
from pathlib import Path
import sys
import xml.etree.ElementTree as ET
emulator = Path(sys.argv[1])
props = dict(line.split('=', 1) for line in (emulator / 'source.properties').read_text().splitlines() if '=' in line)
ET.register_namespace('common', 'http://schemas.android.com/repository/android/common/02')
ET.register_namespace('xsi', 'http://www.w3.org/2001/XMLSchema-instance')
root = ET.Element('{http://schemas.android.com/repository/android/common/02}repository', {'xmlns:generic': 'http://schemas.android.com/repository/android/generic/02'})
package = ET.SubElement(root, 'localPackage', {'path': 'emulator', 'obsolete': 'false'})
ET.SubElement(package, 'type-details', {'{http://www.w3.org/2001/XMLSchema-instance}type': 'generic:genericDetailsType'})
revision = ET.SubElement(package, 'revision')
for tag, value in zip(('major', 'minor', 'micro'), props['Pkg.Revision'].strip().split('.')[:3]):
    ET.SubElement(revision, tag).text = str(int(value))
ET.SubElement(package, 'display-name').text = 'Android Emulator'
ET.ElementTree(root).write(emulator / 'package.xml', encoding='utf-8', xml_declaration=True)
PY
  fi
}

if [ "$MODE" = "install" ]; then
  if [ "${EMULATOR_CACHE_HIT:-false}" != "true" ]; then
    work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/openless-emulator.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    for attempt in 1 2 3; do
      echo "[emulator] Installing pinned emulator 16555280 + API 35 x86_64 image (attempt $attempt)"
      if curl -fL --connect-timeout 30 --max-time 180 \
        -o "$work/emulator.zip" https://dl.google.com/android/repository/emulator-linux_x64-16555280.zip \
        && unzip -tq "$work/emulator.zip" \
        && unzip -oq "$work/emulator.zip" -d "$work" \
        && validate_emulator "$work/emulator/emulator"; then
        rm -rf "$ANDROID_HOME/emulator"
        mv "$work/emulator" "$ANDROID_HOME/emulator"
        register_emulator
        if sdkmanager 'system-images;android-35;google_apis;x86_64' && validate_image; then
          break
        fi
        rm -rf "$ANDROID_HOME/emulator"
      fi
      rm -rf "$work/emulator" "$IMAGE_DIR"
      if [ "$attempt" -eq 3 ]; then
        echo "::error::Failed to install pinned Android emulator after 3 attempts" >&2
        exit 1
      fi
      sleep 15
    done
  fi
  validate_emulator "$ANDROID_HOME/emulator/emulator"
  validate_image
  register_emulator
  exit 0
fi

export ANDROID_AVD_HOME="${RUNNER_TEMP:-/tmp}/openless-ci-avds"
mkdir -p "$ANDROID_AVD_HOME"
avd="${RUNNER_TEMP:-/tmp}/openless-ci.avd"
printf 'no\n' | avdmanager create avd --force --name openless-ci \
  --package 'system-images;android-35;google_apis;x86_64' --path "$avd"
sed '/^hw[.]keyboard[ =]/d' "$avd/config.ini" > "$avd/config.ini.tmp"
mv "$avd/config.ini.tmp" "$avd/config.ini"
echo 'hw.keyboard=no' >> "$avd/config.ini"

log="${RUNNER_TEMP:-/tmp}/openless-android-emulator.log"
emulator_pid=""
cleanup() {
  status=$?
  trap - EXIT
  if [ -n "$emulator_pid" ] && kill -0 "$emulator_pid" 2> /dev/null; then
    timeout --kill-after=5s 10s adb -s emulator-5554 emu kill > /dev/null 2>&1 || true
    kill "$emulator_pid" 2> /dev/null || true
    for _ in {1..10}; do
      kill -0 "$emulator_pid" 2> /dev/null || break
      sleep 1
    done
    if kill -0 "$emulator_pid" 2> /dev/null; then
      kill -KILL "$emulator_pid" 2> /dev/null || true
    fi
    wait "$emulator_pid" 2> /dev/null || true
  fi
  rm -rf "$avd" "$ANDROID_AVD_HOME"
  if [ "$status" -ne 0 ]; then cat "$log" >&2 || true; fi
  exit "$status"
}
trap cleanup EXIT

"$ANDROID_HOME/emulator/emulator" -avd openless-ci -port 5554 -no-window \
  -gpu swiftshader_indirect -no-snapshot -noaudio -no-boot-anim > "$log" 2>&1 &
emulator_pid=$!
export ANDROID_SERIAL=emulator-5554

timeout 600s bash -c '
  until [ "$(adb -s emulator-5554 shell getprop sys.boot_completed 2>/dev/null | tr -d "\r")" = "1" ]; do
    kill -0 "$1" 2>/dev/null || exit 1
    sleep 2
  done
' bash "$emulator_pid"

adb -s emulator-5554 shell input keyevent 82
for setting in window_animation_scale transition_animation_scale animator_duration_scale; do
  adb -s emulator-5554 shell settings put global "$setting" 0
done

cd "$ANDROID_ROOT"
chmod +x ./gradlew
GRADLE_ARGS=(
  --project-dir "$ANDROID_ROOT"
  :app:connectedDebugAndroidTest
  -PopenlessAbis=x86_64
  -x :app:verifyNativePayload
  --no-daemon
)
if [ -n "${OPENLESS_ANDROID_EMULATOR_STAGE:-}" ] && [ -d "${OPENLESS_ANDROID_EMULATOR_STAGE}" ]; then
  GRADLE_ARGS+=("-PopenlessNativeStage=${OPENLESS_ANDROID_EMULATOR_STAGE}")
elif [ -n "${OPENLESS_CACHE_ROOT:-}" ] && [ -d "${OPENLESS_CACHE_ROOT}/android-native-stage-x86_64" ]; then
  GRADLE_ARGS+=("-PopenlessNativeStage=${OPENLESS_CACHE_ROOT}/android-native-stage-x86_64")
fi
./gradlew "${GRADLE_ARGS[@]}"
