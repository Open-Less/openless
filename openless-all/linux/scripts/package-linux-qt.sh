#!/usr/bin/env bash
# 打 Linux Qt6 宿主（QtWebEngine = Chromium，原生 Wayland + layer-shell 浮层）。
#
# 组成：
#   /usr/lib/openless/openless-qt           窗口层（Qt，Chromium 渲染）
#   /usr/lib/openless/openless-linux-web    后端 + HTTP 命令桥（Rust，无头运行）
#   /usr/lib/openless/web/dist              官方 React 前端产物
#   /usr/bin/openless                       启动器（exec 窗口层，后端由它拉起）
#
# 依赖说明：WebEngine 必须动态链接系统库（LGPLv3 要求可替换），
# 所以这里不捆绑相关库，只在 Depends 里声明。
set -euo pipefail

APP_ROOT=$(cd "$(dirname "$0")/../../app" && pwd)
cd "$APP_ROOT"

EDITION=ui
FORMATS=all
while (($#)); do
  case "$1" in
    --edition)
      [ "$#" -ge 2 ] || { echo '--edition requires cli, ui, or all' >&2; exit 2; }
      EDITION=$2; shift 2 ;;
    --edition=*) EDITION=${1#*=}; shift ;;
    --formats)
      [ "$#" -ge 2 ] || { echo '--formats requires deb, rpm, or all' >&2; exit 2; }
      FORMATS=$2; shift 2 ;;
    --formats=*) FORMATS=${1#*=}; shift ;;
    --help|-h)
      echo 'Usage: package-linux-qt.sh [--edition cli|ui|all] [--formats deb|rpm|all] (defaults: ui, all)'
      echo 'Existing OPENLESS_* build, binary, version and output overrides remain supported.'
      exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done
case "$EDITION" in cli|ui|all) ;; *) echo "Invalid edition: $EDITION" >&2; exit 2 ;; esac
case "$FORMATS" in deb|rpm|all) ;; *) echo "Invalid formats: $FORMATS" >&2; exit 2 ;; esac
if ! command -v rpmbuild >/dev/null; then
  if [ "$FORMATS" = rpm ]; then
    echo 'rpmbuild is required for --formats rpm' >&2; exit 1
  elif [ "$FORMATS" = all ]; then
    echo 'Skipping RPM output: rpmbuild is not installed' >&2
    FORMATS=deb
  fi
fi
VERSION=${OPENLESS_LINUX_VERSION:?set OPENLESS_LINUX_VERSION (e.g. 2.0.2-Beta.3-172)}
# 包序号与 ../linux/host/package-revision 交叉校验：CI 用它算版本号，
# 两边不一致会打出同名不同内容的包。
REVISION=$(cat "$APP_ROOT/../linux/host/package-revision")
EXPECTED_VERSION="${VERSION%-*}-${REVISION}"
if [ "$VERSION" != "$EXPECTED_VERSION" ]; then
  echo "OPENLESS_LINUX_VERSION ($VERSION) does not match ../linux/host/package-revision ($REVISION)" >&2
  exit 1
fi

TARGET_DIR=${CARGO_TARGET_DIR:-$APP_ROOT/target}/release
HOST_BIN=${OPENLESS_HOST_BINARY:-$TARGET_DIR/openless-linux-web}
GPUI_BIN=${OPENLESS_GPUI_BINARY:-}
if [[ -n "$GPUI_BIN" && "$EDITION" != ui ]]; then
  echo "OPENLESS_GPUI_BINARY requires --edition ui" >&2
  exit 2
fi
# Rebuild here as well as in CI: a cached release binary must never be packaged
# after Linux host changes. Providing a binary skips only this explicit override.
if [[ -z "${OPENLESS_HOST_BINARY:-}" && -z "$GPUI_BIN" ]]; then
  echo "Building the Rust backend"
  cargo build --locked --release -p openless-linux-host -p openless-linux-web
fi
QT_BIN=${OPENLESS_QT_BINARY:-$TARGET_DIR/openless-qt}
DIST_DIR=${OPENLESS_WEB_DIST:-$APP_ROOT/../linux/web/dist}
PLUGIN_ROOT=${OPENLESS_FCITX5_PLUGIN_ROOT:-"$APP_ROOT/../linux/fcitx5-plugin/build"}
PACKAGING="$APP_ROOT/../linux/host/packaging"
ICON_DIR="$APP_ROOT/../linux/host/packaging/icons"
OUTPUT=${OPENLESS_PACKAGE_OUTPUT:-${CARGO_TARGET_DIR:-$APP_ROOT/target}/linux-host-packages}

require_file() {
  [ -s "$1" ] || { echo "missing or empty $1" >&2; exit 1; }
}

require_file "${GPUI_BIN:-$HOST_BIN}"
if [ "$EDITION" != cli ]; then
if [[ -z "$GPUI_BIN" ]]; then
# Always compile for the current distro/toolchain, regardless of checkout mtimes.
# OPENLESS_QT_BINARY is the only explicit opt-in to packaging a prebuilt host.
if [ -z "${OPENLESS_QT_BINARY:-}" ]; then
  if [ "${OPENLESS_SKIP_QT_BUILD:-0}" = 1 ]; then
    echo 'OPENLESS_SKIP_QT_BUILD requires an explicit OPENLESS_QT_BINARY' >&2
    exit 2
  fi
  QT_BUILD=${CARGO_TARGET_DIR:-$APP_ROOT/target}/linux-qt-build
  qt_args=(-DCMAKE_BUILD_TYPE=Release)
  if [ -n "${OPENLESS_QT_PREFIX:-}" ]; then qt_args+=("-DCMAKE_PREFIX_PATH=$OPENLESS_QT_PREFIX"); fi
  cmake -S "$APP_ROOT/../linux/qt" -B "$QT_BUILD" "${qt_args[@]}"
  cmake --build "$QT_BUILD" --parallel
  install -Dm755 "$QT_BUILD/openless-qt" "$QT_BIN"
fi
GTK_BIN=${OPENLESS_GTK_BINARY:-${CARGO_TARGET_DIR:-$APP_ROOT/target}/release/openless-gtk}
if [ -z "${OPENLESS_GTK_BINARY:-}" ]; then
  GTK_BUILD=${CARGO_TARGET_DIR:-$APP_ROOT/target}/linux-gtk-build
  cmake -S "$APP_ROOT/../linux/gtk" -B "$GTK_BUILD" -DCMAKE_BUILD_TYPE=Release
  cmake --build "$GTK_BUILD" --parallel
  install -Dm755 "$GTK_BUILD/openless-gtk" "$GTK_BIN"
fi
require_file "$GTK_BIN"
require_file "$QT_BIN"
require_file "$HOST_BIN"
require_file "$DIST_DIR/index.html"

# 前端包必须比源码新：之前打过一版包，Rust 改了、dist 还是 11 号的旧构建，
# 装上去 Linux 的能力屏蔽（本地模型 / 剪贴板插入）全都不生效。
if [ "${OPENLESS_SKIP_DIST_CHECK:-0}" != "1" ]; then
  newest_src=$(find "$APP_ROOT/src" -type f -newer "$DIST_DIR/index.html" -print -quit 2>/dev/null || true)
  if [ -n "$newest_src" ]; then
    echo "前端 dist 比源码旧（例如 $newest_src）。先重新构建：" >&2
    echo "  VITE_OPENLESS_PLATFORM=gtk npx vite build --outDir ../linux/web/dist --emptyOutDir" >&2
    exit 1
  fi
fi
fi # Qt/GTK inputs
require_file "$PACKAGING/openless.desktop"

# fcitx5 插件必须现编：仓库里的 build/ 产物可能是旧的。
if [ "${OPENLESS_SKIP_FCITX5_PLUGIN:-0}" != "1" ]; then
  echo "building the fcitx5 plugin into $PLUGIN_ROOT"
  cmake -S "$APP_ROOT/../linux/fcitx5-plugin" -B "$PLUGIN_ROOT" -DCMAKE_BUILD_TYPE=Release >/dev/null
  cmake --build "$PLUGIN_ROOT" -j"$(nproc)" >/dev/null
fi
require_file "$PLUGIN_ROOT/libopenless.so"
require_file "$PLUGIN_ROOT/openless.conf"
fi # UI-only build inputs; CLI packaging never invokes Qt/GTK/Fcitx5 tools.

if [[ -n "$GPUI_BIN" ]]; then
  ADDON_SCRIPT="$APP_ROOT/../linux/scripts/gpui-dev-fcitx5.sh"
  require_file "$ADDON_SCRIPT"
  if [[ -e "$OUTPUT" && ( ! -d "$OUTPUT" || -n "$(find "$OUTPUT" -mindepth 1 -maxdepth 1 -print -quit)" ) ]]; then
    echo "Use a new or empty GPUI output directory: $OUTPUT" >&2
    exit 1
  fi
else
  rm -rf "$OUTPUT"
fi
mkdir -p "$OUTPUT"

# Package transactions never manage users' desktop or IME sessions.
# An updated addon is picked up at the user's next normal IME/session restart.
WORK="$OUTPUT/.work"
mkdir -p "$WORK"
POST_INSTALL="$WORK/openless-fcitx5-postinst"
cat > "$POST_INSTALL" << 'EOF'
#!/bin/sh
# No user-session enumeration, D-Bus activation, IME restart, or application restart.
exit 0
EOF
chmod 0755 "$POST_INSTALL"

# Embed the hook so cleanup also works after the payload has been removed.
gpui_deb_hooks() {
  local control=$1
  {
    echo '#!/bin/sh'
    echo 'format=deb'
    echo 'case "$1" in configure|triggered|abort-upgrade) action=reconcile ;; *) exit 0 ;; esac'
    tail -n +2 "$ADDON_SCRIPT"
  } > "$control/postinst"
  {
    echo '#!/bin/sh'
    echo 'format=deb'
    echo 'case "$1" in remove|purge|abort-install) action=remove ;; *) exit 0 ;; esac'
    tail -n +2 "$ADDON_SCRIPT"
  } > "$control/postrm"
  chmod 0755 "$control/postinst" "$control/postrm"
  cat > "$control/triggers" <<'EOF'
interest-noawait /usr/bin/openless
interest-noawait /usr/share/fcitx5/addon/openless.conf
interest-noawait /usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so
EOF
}

gpui_rpm_hook() {
  echo "$1"
  echo 'format=rpm'
  echo "$2"
  # rpmbuild expands macro escapes inside scriptlets too.
  tail -n +2 "$ADDON_SCRIPT" | sed 's/%/%%/g'
}

stage_common() {
  local root=$1
  if [[ -n "$GPUI_BIN" ]]; then
    install -Dm755 "$GPUI_BIN" "$root/usr/lib/$PKG_NAME/openless"
    install -d "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/$PKG_NAME"
    ln -s "../lib/$PKG_NAME/openless" "$root/usr/bin/$PKG_NAME"
    sed -e "s/^Exec=.*/Exec=$PKG_NAME/" -e "s/^Icon=.*/Icon=$PKG_NAME/" \
        -e 's/^Name=.*/Name=OpenLess GPUI Dev/' "$PACKAGING/openless.desktop" \
        > "$root/usr/share/applications/$PKG_NAME.desktop"
    for spec in "32x32:32x32.png" "64x64:64x64.png" "128x128:128x128.png" \
                "256x256:128x128@2x.png" "512x512:icon.png"; do
      install -Dm644 "$ICON_DIR/${spec#*:}" \
        "$root/usr/share/icons/hicolor/${spec%%:*}/apps/$PKG_NAME.png"
    done
    printf 'OpenLess %s\n' "$VERSION" > "$root/usr/share/$PKG_NAME/version"
    printf '%s\n' "$edition" > "$root/usr/share/$PKG_NAME/edition"
    install -d "$root/usr/share/doc/$PKG_NAME"
    cp "$APP_ROOT"/crates/micyou-dsp/LICENSE* "$APP_ROOT"/crates/micyou-dsp/UPSTREAM.md \
        "$APP_ROOT/crates/openless-gpui/resources/icons-LICENSE" "$root/usr/share/doc/$PKG_NAME/"
    # Keep the developer addon private when the system already has the release addon.
    install -Dm755 "$PLUGIN_ROOT/libopenless.so" "$root/usr/lib/$PKG_NAME/resources/linux-fcitx5-plugin/libopenless.so"
    install -Dm644 "$PLUGIN_ROOT/openless.conf" "$root/usr/lib/$PKG_NAME/resources/linux-fcitx5-plugin/openless.conf"
    return
  fi
  install -Dm755 "$HOST_BIN" "$root/usr/lib/openless/openless-linux-web"
  install -Dm755 "$APP_ROOT/../linux/scripts/openless" "$root/usr/bin/openless"
  install -d "$root/usr/share/openless"
  printf 'OpenLess %s\n' "$VERSION" > "$root/usr/share/openless/version"
  printf '%s\n' "$edition" > "$root/usr/share/openless/edition"
  [ "$edition" != cli ] || return 0
  install -Dm755 "$QT_BIN" "$root/usr/lib/openless/openless-qt"
  install -Dm755 "$GTK_BIN" "$root/usr/lib/openless/openless-gtk"
  # Do not silently regress to the legacy 127.0.0.1:PORT handshake: it leaves
  # the Qt host waiting forever (and can therefore hide a stale binary in a new deb).
  grep -aq 'OPENLESS_READY=' "$HOST_BIN" || {
    echo "The packaged backend does not implement the OPENLESS_READY handshake" >&2
    exit 1
  }
  mkdir -p "$root/usr/lib/openless/web/dist"
  cp -a "$DIST_DIR/." "$root/usr/lib/openless/web/dist/"
  install -Dm644 "$PACKAGING/openless.desktop" "$root/usr/share/applications/openless.desktop"
  [ -f "$PACKAGING/top.openless.OpenLess.metainfo.xml" ] && \
    install -Dm644 "$PACKAGING/top.openless.OpenLess.metainfo.xml" \
      "$root/usr/share/metainfo/top.openless.OpenLess.metainfo.xml"
  for spec in "32x32:32x32.png" "64x64:64x64.png" "128x128:128x128.png" \
              "256x256:128x128@2x.png" "512x512:icon.png"; do
    install -Dm644 "$ICON_DIR/${spec#*:}" \
      "$root/usr/share/icons/hicolor/${spec%%:*}/apps/openless.png"
  done
  # LGPLv3 合规：随包附带 Qt / QtWebEngine / LayerShellQt 的许可证与声明。
  install -Dm644 "$APP_ROOT/../linux/qt/THIRD-PARTY.md" \
    "$root/usr/share/doc/openless/THIRD-PARTY.md"
  for pkg in libqt6core6 libqt6webenginecore6 liblayershellqtinterface5 liblayershellqtinterface6; do
    if [ -f "/usr/share/doc/$pkg/copyright" ]; then
      install -Dm644 "/usr/share/doc/$pkg/copyright" \
        "$root/usr/share/doc/openless/licenses/$pkg.txt"
    fi
  done
}

editions=("$EDITION")
[ "$EDITION" != all ] || editions=(ui cli)
for edition in "${editions[@]}"; do
PKG_NAME=openless
ARTIFACT_NAME=OpenLess-Linux
CONFLICTS=openless-cli
DEB_DEPENDS='fcitx5, fcitx5-module-dbus, fcitx5-frontend-qt6, libc6, libgcc-s1, libstdc++6, libasound2t64 | libasound2, libdbus-1-3, libpipewire-0.3-0, libqt6core6, libqt6gui6, libqt6widgets6, libqt6network6, libqt6webenginecore6, libqt6webenginewidgets6, qt6-wayland, libfcitx5core7, libfcitx5config6, libfcitx5utils2'
DEB_RECOMMENDS='Recommends: python3-gi, gir1.2-ibus-1.0, pavucontrol, mesa-vulkan-drivers, libgtk-4-1 (>= 4.12), libwebkitgtk-6.0-4, libgtk4-layer-shell0, libsoup-3.0-0'
if [[ "$edition" = ui && -z "$GPUI_BIN" ]]; then
  qt_needed=$(readelf -d "$QT_BIN")
  if grep -Eq 'libQt5|libLayerShellQtInterface\.so\.5' <<< "$qt_needed"; then
    echo 'Refusing to package a Qt 6 shell linked against Qt 5' >&2; exit 1
  fi
  if grep -Fq '[libLayerShellQtInterface.so.6]' <<< "$qt_needed"; then
    DEB_DEPENDS+=', liblayershellqtinterface6, layer-shell-qt'
  fi
fi
RPM_DEPENDS='fcitx5, fcitx5-qt6, qt6-qtwebengine, qt6-qtwayland, layer-shell-qt, alsa-lib, dbus-libs, pipewire-libs'
RPM_RECOMMENDS='Recommends: python3-gobject, ibus-libs, gtk4, webkitgtk6.0, gtk4-layer-shell, libsoup3'
if [[ -n "$GPUI_BIN" ]]; then
  PKG_NAME=openless-gpui-dev
  ARTIFACT_NAME=OpenLess-GPUI-Dev-Linux
  CONFLICTS=
  DEB_DEPENDS='fcitx5, fcitx5-module-dbus, libc6, libgcc-s1, libstdc++6, libdbus-1-3, libpipewire-0.3-0, libpulse0, libasound2t64 | libasound2, libfontconfig1, libxcb1, libxkbcommon-x11-0, libvulkan1, libwayland-client0, libfcitx5core7, libfcitx5config6, libfcitx5utils2'
  DEB_RECOMMENDS='Recommends: python3-gi, gir1.2-ibus-1.0, mesa-vulkan-drivers'
  RPM_DEPENDS='fcitx5, alsa-lib, dbus-libs, pipewire-libs, pulseaudio-libs, fontconfig, libxcb, libxkbcommon-x11, vulkan-loader, wayland-libs'
  RPM_RECOMMENDS='Recommends: python3-gobject, ibus-libs, mesa-vulkan-drivers'
fi
if [ "$edition" = cli ]; then
  PKG_NAME=openless-cli
  ARTIFACT_NAME=OpenLess-CLI-Linux
  CONFLICTS=openless
  DEB_DEPENDS='libc6, libgcc-s1, libasound2t64 | libasound2, libdbus-1-3, libpipewire-0.3-0'
  DEB_RECOMMENDS=
  RPM_DEPENDS='alsa-lib, dbus-libs, pipewire-libs'
  RPM_RECOMMENDS=
fi
DEB_ROOT="$WORK/$edition/deb-root"
mkdir -p "$WORK/$edition"
stage_common "$DEB_ROOT"
if [[ "$edition" = ui && -z "$GPUI_BIN" ]]; then
install -Dm755 "$PLUGIN_ROOT/libopenless.so" \
  "$DEB_ROOT/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so"
install -Dm644 "$PLUGIN_ROOT/openless.conf" "$DEB_ROOT/usr/share/fcitx5/addon/openless.conf"
# 记录插件校验和：用户本地残留的旧插件（或被发行版覆盖）能一眼看出来。
install -d "$DEB_ROOT/usr/share/openless"
printf 'openless %s fcitx5-addon-sha256 %s\n' "$VERSION" \
  "$(sha256sum "$DEB_ROOT/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so" | cut -d' ' -f1)" \
  > "$DEB_ROOT/usr/share/openless/fcitx5-addon.sha256"
fi
install -d "$DEB_ROOT/DEBIAN"
grep -v '^$' > "$DEB_ROOT/DEBIAN/control" << EOF
Package: $PKG_NAME
Version: $VERSION
Section: utils
Priority: optional
Architecture: amd64
Maintainer: OpenLess Contributors
Description: OpenLess for Linux - voice dictation and writing assistant
Depends: $DEB_DEPENDS
$DEB_RECOMMENDS
${CONFLICTS:+Conflicts: $CONFLICTS}
Homepage: https://github.com/Open-Less/openless
EOF
if [[ -n "$GPUI_BIN" ]]; then
  gpui_deb_hooks "$DEB_ROOT/DEBIAN"
elif [ "$edition" = ui ]; then
  install -m755 "$POST_INSTALL" "$DEB_ROOT/DEBIAN/postinst"
  cp "$POST_INSTALL" "$DEB_ROOT/DEBIAN/postrm"
fi
bash "$APP_ROOT/../linux/scripts/check-system-libs.sh" "$DEB_ROOT"
if [ "$FORMATS" != rpm ]; then
  dpkg-deb --build --root-owner-group "$DEB_ROOT" \
    "$OUTPUT/${ARTIFACT_NAME}-${VERSION}-x86_64.deb"
fi

# ── rpm ─────────────────────────────────────────────────────────────────────
if [ "$FORMATS" != deb ]; then
  RPM_ROOT="$WORK/$edition/rpm-root"
  rm -rf "$RPM_ROOT"
  cp -a "$DEB_ROOT" "$RPM_ROOT"
  rm -rf "$RPM_ROOT/DEBIAN"
  bash "$APP_ROOT/../linux/scripts/check-system-libs.sh" "$RPM_ROOT"
  # RPM 系发行版把 fcitx5 插件放在 /usr/lib64
  if [[ "$edition" = ui && -z "$GPUI_BIN" ]]; then
  mkdir -p "$RPM_ROOT/usr/lib64/fcitx5"
  mv "$RPM_ROOT/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so" \
    "$RPM_ROOT/usr/lib64/fcitx5/libopenless.so"
  fi
  cat > "$WORK/$edition/openless.spec" << EOF
Name: $PKG_NAME
Version: ${VERSION%%-*}
Release: ${VERSION##*-}
Summary: OpenLess for Linux
License: AGPL-3.0-only
BuildArch: x86_64
# Do not strip/split debuginfo after staging: the Fcitx5 addon bytes must
# still match /usr/share/openless/fcitx5-addon.sha256 in this RPM.
%global debug_package %{nil}
%global _build_id_links none
%global __strip /bin/true
%global __os_install_post %{nil}
Requires: $RPM_DEPENDS
$RPM_RECOMMENDS
${CONFLICTS:+Conflicts: $CONFLICTS}
%description
OpenLess Linux $edition edition: voice dictation and writing assistant.
%prep
%build
%install
rm -rf %{buildroot}
mkdir -p %{buildroot}
cp -a "$RPM_ROOT/." "%{buildroot}/"
%files
EOF
  if [[ -n "$GPUI_BIN" ]]; then
    cat >> "$WORK/$edition/openless.spec" << EOF
/usr/bin/$PKG_NAME
/usr/lib/$PKG_NAME
/usr/share/$PKG_NAME
/usr/share/applications/$PKG_NAME.desktop
/usr/share/icons/hicolor/*/apps/$PKG_NAME.png
/usr/share/doc/$PKG_NAME
EOF
    {
      gpui_rpm_hook '%post' 'action=reconcile'
      gpui_rpm_hook '%preun' '[ "$1" -eq 0 ] || exit 0; action=remove'
      gpui_rpm_hook '%triggerin -- openless' 'action=reconcile'
      gpui_rpm_hook '%triggerpostun -- openless' '[ "$1" -gt 0 ] || exit 0; action=reconcile'
    } >> "$WORK/$edition/openless.spec"
  else
    cat >> "$WORK/$edition/openless.spec" << EOF
/usr/bin/openless
/usr/lib/openless
/usr/share/openless/version
/usr/share/openless/edition
EOF
  if [ "$edition" = ui ]; then
    cat >> "$WORK/$edition/openless.spec" << EOF
/usr/share/applications/openless.desktop
/usr/share/icons/hicolor/*/apps/openless.png
/usr/share/fcitx5/addon/openless.conf
/usr/lib64/fcitx5/libopenless.so
/usr/share/doc/openless
/usr/share/metainfo/top.openless.OpenLess.metainfo.xml
/usr/share/openless/fcitx5-addon.sha256
EOF
  fi
  fi
  if rpmbuild --define "_topdir $WORK/$edition/rpmtop" --define "_rpmdir $WORK/$edition/rpmout" -bb \
      "$WORK/$edition/openless.spec" >"$WORK/$edition/rpmbuild.log" 2>&1; then
    dest="$OUTPUT/${ARTIFACT_NAME}-$VERSION-x86_64.rpm"
    while IFS= read -r built; do
      [ "$built" = "$dest" ] || mv -f "$built" "$dest"
    done < <(find "$WORK/$edition/rpmout" -name '*.rpm')
  else
    echo "rpmbuild failed; log: $WORK/$edition/rpmbuild.log" >&2
    cat "$WORK/$edition/rpmbuild.log" >&2
    exit 1
  fi
fi

done # editions

shopt -s nullglob
artifacts=("$OUTPUT"/*.deb "$OUTPUT"/*.rpm)
[ "${#artifacts[@]}" -gt 0 ]
(cd "$OUTPUT"; artifacts=(./*.deb ./*.rpm); sha256sum "${artifacts[@]}" > SHA256SUMS)
echo "done: $OUTPUT"
ls -la "${artifacts[@]}"
