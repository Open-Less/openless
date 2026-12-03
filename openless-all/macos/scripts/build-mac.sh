#!/usr/bin/env bash
# Build macOS .app/.dmg (INSTALL=0 to skip installing to /Applications).

set -euo pipefail

cd "$(dirname "$0")/../../app"

APP="src-tauri/target/release/bundle/macos/OpenLess.app"
INFO="$APP/Contents/Info.plist"
DMG_DIR="src-tauri/target/release/bundle/dmg"
INSTALL="${INSTALL:-1}"

if [ -z "${APPLE_CERTIFICATE:-}" ] && [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then
  export APPLE_SIGNING_IDENTITY="-"
  echo "▶ 未检测到 Apple 签名证书，使用 ad-hoc 签名（下载分发仍会触发 Gatekeeper）"
else
  echo "▶ 检测到 Apple 签名环境，交给 Tauri 做 Developer ID 签名 / 公证"
fi

source ../macos/scripts/macos-build-env.sh
echo "▶ Cargo release codegen units: ${CARGO_PROFILE_RELEASE_CODEGEN_UNITS} (macOS only)"
echo "▶ Cargo release strip: ${CARGO_PROFILE_RELEASE_STRIP} (macOS only)"
echo "▶ Rust proc-macro host wrapper: ${RUSTC_WRAPPER}"

echo "▶ tauri build"
TAURI_BUILD_ARGS=(build --ci)
case "$(uname -m)" in
  arm64)
    MAC_BUNDLE_ARCH="aarch64"
    TAURI_BUILD_ARGS+=(--config src-tauri/tauri.macos.conf.json)
    ;;
  x86_64)
    MAC_BUNDLE_ARCH="x64"
    ;;
  *)
    echo "✗ 不支持的 macOS 构建架构：$(uname -m)"
    exit 1
    ;;
esac
if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ] || [ -n "${TAURI_SIGNING_PRIVATE_KEY_PATH:-}" ]; then
  TAURI_BUILD_ARGS+=(--config '{"bundle":{"createUpdaterArtifacts":true}}')
fi
if [ "${OPENLESS_SKIP_BEFORE_BUILD:-0}" = "1" ] && [ -f "dist/index.html" ]; then
  TAURI_BUILD_ARGS+=(--config '{"build":{"beforeBuildCommand":""}}')
fi
APP_VERSION="$(node -p "require('./package.json').version")"
DMG_PATH="$DMG_DIR/OpenLess_${APP_VERSION}_${MAC_BUNDLE_ARCH}.dmg"

rm -rf "$APP"
rm -f "$DMG_PATH" "${APP}.tar.gz" "${APP}.tar.gz.sig"
TAURI_BUILD_ARGS+=(-- --locked --timings)
if [ "$MAC_BUNDLE_ARCH" = "aarch64" ]; then
  DMG_LAYOUT_ENV_DIR="$(mktemp -d "${TMPDIR:-/tmp}/openless-dmg-python.XXXXXX")"
  cleanup_dmg_environment() { rm -rf "$DMG_LAYOUT_ENV_DIR"; }
  trap cleanup_dmg_environment EXIT
  python3 -m venv "$DMG_LAYOUT_ENV_DIR"
  DMG_LAYOUT_PYTHON="$DMG_LAYOUT_ENV_DIR/bin/python3"
  "$DMG_LAYOUT_PYTHON" -m pip install --quiet --disable-pip-version-check \
    --only-binary=:all: --no-deps --require-hashes -r ../macos/scripts/macos-dmg-requirements.txt
  "$DMG_LAYOUT_PYTHON" ../macos/scripts/macos-dmg-layout.test.py
  CI=true TAURI_BUNDLER_DMG_IGNORE_CI=false \
    OPENLESS_DMG_LAYOUT_ROOT="$PWD" OPENLESS_DMG_LAYOUT_PYTHON="$DMG_LAYOUT_PYTHON" \
    OPENLESS_DMG_LAYOUT_STAMP="$DMG_LAYOUT_ENV_DIR/layout-applied" \
    PATH="$PWD/../macos/scripts/macos-dmg-bin:$PATH" npm run tauri -- "${TAURI_BUILD_ARGS[@]}"
  if [ ! -s "$DMG_LAYOUT_ENV_DIR/layout-applied" ]; then
    echo "✗ Tauri 未调用 DMG 布局步骤，中止交付"
    exit 1
  fi
  "$DMG_LAYOUT_PYTHON" ../macos/scripts/macos-dmg-layout.py verify "$DMG_PATH"
  cleanup_dmg_environment
  trap - EXIT
else
  npm run tauri -- "${TAURI_BUILD_ARGS[@]}"
fi

if [ ! -f "$APP/Contents/MacOS/openless" ]; then
  echo "✗ $APP 缺失或不是本次构建的产物（打包未完成），中止"
  exit 1
fi
if [ ! -f "$DMG_PATH" ]; then
  echo "✗ 未找到本次构建的 DMG：$DMG_PATH（tauri build 未完成打包）"
  exit 1
fi

echo "▶ 校验 Info.plist / 签名"
/usr/libexec/PlistBuddy -c "Print :NSMicrophoneUsageDescription" "$INFO" > /dev/null
bash ../macos/scripts/check-macos-audio-usage-description.sh "$INFO"
codesign -d --entitlements :- "$APP" 2> /dev/null | grep -q "com.apple.security.device.audio-input"
codesign --verify --deep --strict --verbose=2 "$APP" 2>&1 | tail -2

if [ -e "$APP/Contents/MacOS/mlx.metallib" ] || [ -e "$APP/Contents/Resources/mlx.metallib" ]; then
  echo "✗ app 包含已下架的 MLX 运行资源"
  exit 1
fi
if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ] || [ -n "${TAURI_SIGNING_PRIVATE_KEY_PATH:-}" ]; then
  test -f "${APP}.tar.gz" || {
    echo "✗ 未找到 Tauri updater archive"
    exit 1
  }
fi

HAS_DEVELOPER_ID=0
if [ -n "${APPLE_CERTIFICATE:-}" ] \
  || { [ -n "${APPLE_SIGNING_IDENTITY:-}" ] && [ "${APPLE_SIGNING_IDENTITY}" != "-" ]; }; then
  HAS_DEVELOPER_ID=1
fi
HAS_NOTARIZATION_CREDENTIALS=0
if { [ -n "${APPLE_ID:-}" ] \
  && [ -n "${APPLE_PASSWORD:-}" ] \
  && [ -n "${APPLE_TEAM_ID:-}" ]; } \
  || { [ -n "${APPLE_API_KEY:-}" ] && [ -n "${APPLE_API_ISSUER:-}" ]; }; then
  HAS_NOTARIZATION_CREDENTIALS=1
fi
if [ "$HAS_DEVELOPER_ID" = "1" ] && [ "$HAS_NOTARIZATION_CREDENTIALS" = "1" ]; then
  echo "▶ 校验 Gatekeeper 与公证票据"
  spctl --assess --type execute --verbose=2 "$APP"
  xcrun stapler validate "$APP"
  xcrun stapler validate "$DMG_PATH"
fi

echo "▶ 清理发布产物扩展属性"
xattr -cr "$APP" 2> /dev/null || true
find "$DMG_DIR" -maxdepth 1 -name '*.dmg' -exec xattr -c {} \; 2> /dev/null || true

echo "▶ 校验 quarantine 属性"
if xattr -pr com.apple.quarantine "$APP" > /dev/null 2>&1; then
  echo "✗ $APP 仍包含 com.apple.quarantine"
  exit 1
fi
while IFS= read -r dmg; do
  if xattr -p com.apple.quarantine "$dmg" > /dev/null 2>&1; then
    echo "✗ $dmg 仍包含 com.apple.quarantine"
    exit 1
  fi
done < <(find "$DMG_DIR" -maxdepth 1 -name '*.dmg' -print)

if [ "$INSTALL" = "1" ]; then
  echo "▶ 装到 /Applications"
  pkill -f "OpenLess.app/Contents/MacOS/openless" 2> /dev/null || true
  sleep 1
  OLD_REQUIREMENT="$(codesign -d -r- /Applications/OpenLess.app 2> /dev/null || true)"
  NEW_REQUIREMENT="$(codesign -d -r- "$APP" 2> /dev/null || true)"
  if [ -z "$NEW_REQUIREMENT" ] || [ "$OLD_REQUIREMENT" != "$NEW_REQUIREMENT" ]; then
    echo "▶ 签名要求已变化，重置辅助功能 / 麦克风授权"
    tccutil reset Accessibility com.openless.app 2> /dev/null || true
    tccutil reset Microphone com.openless.app 2> /dev/null || true
  fi
  rm -rf /Applications/OpenLess.app
  cp -R "$APP" /Applications/
  xattr -dr com.apple.quarantine /Applications/OpenLess.app 2> /dev/null || true
  echo "✓ 装好了：/Applications/OpenLess.app"
  echo "  打开方式：open /Applications/OpenLess.app"
fi
