#!/usr/bin/env bash
# The desktop and control CLI share a process. CLI-only packages omit GPUI.
set -euo pipefail

APP_ROOT=$(cd "$(dirname "$0")/../../app" && pwd)
ALL_ROOT=$(cd -P -- "$APP_ROOT/.." && pwd)
LINUX_ROOT=$(cd -P -- "$ALL_ROOT/linux" && pwd)
DESKTOP_LINUX_ROOT=$(cd -P -- "$ALL_ROOT/desktop/linux" && pwd)
cd "$APP_ROOT"

EDITION=ui
FORMATS=all
local_revision=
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
    --local-revision)
      [[ ${2:-} =~ ^[1-9][0-9]*$ ]] || { echo '--local-revision requires a positive integer' >&2; exit 2; }
      local_revision=$2; shift 2 ;;
    --help|-h)
      echo 'Usage: package-linux.sh [--edition cli|ui|all] [--formats deb|rpm|all] [--local-revision N] (defaults: ui, all)'
      echo 'For local builds only: use root VERSION with revision N instead of setting OPENLESS_LINUX_VERSION.'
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
if [[ -n $local_revision ]]; then
  if [[ -n ${OPENLESS_LINUX_VERSION:-} || ${OPENLESS_LINUX_CI:-0} == 1 || ${CI:-} =~ ^(true|1)$ ]]; then
    echo '--local-revision cannot be used in CI or with OPENLESS_LINUX_VERSION' >&2
    exit 2
  fi
  VERSION=$(<"$ALL_ROOT/../VERSION")
  VERSION="${VERSION:?empty root VERSION}-$local_revision"
else
  VERSION=${OPENLESS_LINUX_VERSION:?set OPENLESS_LINUX_VERSION or use --local-revision N}
  REVISION=$(<"$LINUX_ROOT/host/package-revision")
  EXPECTED_VERSION="${VERSION%-*}-${REVISION}"
  if [ "$VERSION" != "$EXPECTED_VERSION" ]; then
    echo "OPENLESS_LINUX_VERSION ($VERSION) does not match $LINUX_ROOT/host/package-revision ($REVISION)" >&2
    exit 1
  fi
fi
FAST_PACKAGE=0
[ "${OPENLESS_LINUX_FAST:-0}" = 1 ] && FAST_PACKAGE=1

export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$APP_ROOT/target}
TARGET_DIR=$CARGO_TARGET_DIR/release
HOST_BIN=${OPENLESS_HOST_BINARY:-$TARGET_DIR/openless-cli}
DESKTOP_BIN=${OPENLESS_DESKTOP_BINARY:-$TARGET_DIR/openless}
if [[ $EDITION != ui && -z ${OPENLESS_HOST_BINARY:-} ]]; then
  cargo build --locked --release -p openless-linux-runtime --bin openless-cli
fi
if [[ $EDITION != cli && -z ${OPENLESS_DESKTOP_BINARY:-} ]]; then
  cargo build --locked --release --manifest-path "$DESKTOP_LINUX_ROOT/Cargo.toml" --bin openless
fi
PLUGIN_ROOT=${OPENLESS_FCITX5_PLUGIN_ROOT:-"$LINUX_ROOT/fcitx5-plugin/build"}
PACKAGING="$LINUX_ROOT/host/packaging"
ICON_DIR="$LINUX_ROOT/host/packaging/icons"
OUTPUT=${OPENLESS_PACKAGE_OUTPUT:-${CARGO_TARGET_DIR:-$APP_ROOT/target}/linux-host-packages}

require_file() {
  [ -s "$1" ] || { echo "missing or empty $1" >&2; exit 1; }
}

if [ "$EDITION" != ui ]; then require_file "$HOST_BIN"; fi
if [ "$EDITION" != cli ]; then
  require_file "$DESKTOP_BIN"
  require_file "$PACKAGING/openless.desktop"

  if [ "${OPENLESS_SKIP_FCITX5_PLUGIN:-0}" != "1" ]; then
    echo "building the fcitx5 plugin into $PLUGIN_ROOT"
    cmake -S "$LINUX_ROOT/fcitx5-plugin" -B "$PLUGIN_ROOT" -DCMAKE_BUILD_TYPE=Release >/dev/null
    cmake --build "$PLUGIN_ROOT" -j"$(nproc)" >/dev/null
    ctest --test-dir "$PLUGIN_ROOT" --output-on-failure
  fi
  require_file "$PLUGIN_ROOT/libopenless.so"
  require_file "$PLUGIN_ROOT/openless.conf"
fi
mkdir -p "$OUTPUT"
# Only retire this packager's prior artifacts. Never remove the output directory.
rm -f -- "$OUTPUT"/OpenLess-{,CLI-}Linux-*-x86_64.{deb,rpm} "$OUTPUT"/SHA256SUMS{,-linux}
WORK=$(mktemp -d "$OUTPUT/.stage.XXXXXXXX")
trap 'rm -rf -- "$WORK"' EXIT
POST_INSTALL="$WORK/openless-fcitx5-postinst"
cat > "$POST_INSTALL" << 'EOF'
#!/bin/sh
# No user-session enumeration, D-Bus activation, IME restart, or application restart.
exit 0
EOF
chmod 0755 "$POST_INSTALL"

stage_common() {
  local root=$1
  install -Dm755 "$LINUX_ROOT/scripts/openless" "$root/usr/bin/openless"
  install -d "$root/usr/share/openless"
  printf 'OpenLess %s\n' "$VERSION" > "$root/usr/share/openless/version"
  printf '%s\n' "$edition" > "$root/usr/share/openless/edition"
  if [ "$edition" = cli ]; then
    install -Dm755 "$HOST_BIN" "$root/usr/lib/openless/openless-cli"
    return
  fi
  install -Dm755 "$DESKTOP_BIN" "$root/usr/lib/openless/openless"
  # Bundle the pinned Sherpa-ONNX runtime when staged (offline first run).
  # OPENLESS_SHERPA_RUNTIME_DIR points at a dir containing the exact pinned
  # libs (libonnxruntime.so, libsherpa-onnx-c-api.so for v1.13.8); the app
  # verifies their SHA-256s before loading, so a mismatch is ignored.
  if [ -n "${OPENLESS_SHERPA_RUNTIME_DIR:-}" ]; then
    for f in libsherpa-onnx-c-api.so libonnxruntime.so; do
      require_file "$OPENLESS_SHERPA_RUNTIME_DIR/$f"
    done
    install -d "$root/usr/lib/openless/sherpa-onnx/v1.13.8"
    install -Dm644 "$OPENLESS_SHERPA_RUNTIME_DIR/libsherpa-onnx-c-api.so" \
      "$root/usr/lib/openless/sherpa-onnx/v1.13.8/libsherpa-onnx-c-api.so"
    install -Dm644 "$OPENLESS_SHERPA_RUNTIME_DIR/libonnxruntime.so" \
      "$root/usr/lib/openless/sherpa-onnx/v1.13.8/libonnxruntime.so"
  else
    echo "note: OPENLESS_SHERPA_RUNTIME_DIR unset; package ships without bundled Sherpa runtime (first run downloads it)" >&2
  fi
  local notices="$root/usr/share/doc/openless"
  if [ -n "${OPENLESS_NOTICES_DIR:-}" ]; then
    install -Dm644 "$OPENLESS_NOTICES_DIR/THIRD-PARTY.txt" "$notices/THIRD-PARTY.txt"
    install -Dm644 "$OPENLESS_NOTICES_DIR/LICENSE" "$notices/LICENSE"
  else
    node "$ALL_ROOT/desktop/scripts/notices.mjs" "$notices" x86_64-unknown-linux-gnu
  fi
  install -Dm644 "$PACKAGING/openless.desktop" "$root/usr/share/applications/openless.desktop"
  [ -f "$PACKAGING/top.openless.OpenLess.metainfo.xml" ] && \
    install -Dm644 "$PACKAGING/top.openless.OpenLess.metainfo.xml" \
      "$root/usr/share/metainfo/top.openless.OpenLess.metainfo.xml"
  for spec in "32x32:32x32.png" "64x64:64x64.png" "128x128:128x128.png" \
              "256x256:128x128@2x.png" "512x512:icon.png"; do
    install -Dm644 "$ICON_DIR/${spec#*:}" \
      "$root/usr/share/icons/hicolor/${spec%%:*}/apps/openless.png"
  done
}

editions=("$EDITION")
[ "$EDITION" != all ] || editions=(ui cli)
for edition in "${editions[@]}"; do
PKG_NAME=openless
ARTIFACT_NAME=OpenLess-Linux
CONFLICTS=openless-cli
DEB_DEPENDS='fcitx5, fcitx5-module-dbus, libfcitx5core7, libfcitx5config6, libfcitx5utils2, libc6, libgcc-s1, libstdc++6, libasound2t64 | libasound2, libdbus-1-3, libpipewire-0.3-0, libpulse0, libssl3t64 | libssl3, libvulkan1, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libxcb-xfixes0, libxcb-shape0, libx11-6, libwayland-client0, libwayland-cursor0'
DEB_RECOMMENDS='Recommends: python3-gi, gir1.2-ibus-1.0, pavucontrol, mesa-vulkan-drivers, fonts-noto-core, fonts-noto-cjk'
RPM_DEPENDS='fcitx5, alsa-lib, dbus-libs, pipewire-libs, pulseaudio-libs, vulkan-loader, libxkbcommon-x11, libxcb, libX11, libwayland-client, libwayland-cursor, fontconfig'
RPM_RECOMMENDS='Recommends: python3-gobject, ibus-libs, mesa-vulkan-drivers'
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
if [ "$edition" = ui ]; then
install -Dm755 "$PLUGIN_ROOT/libopenless.so" \
  "$DEB_ROOT/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so"
install -Dm644 "$PLUGIN_ROOT/openless.conf" "$DEB_ROOT/usr/share/fcitx5/addon/openless.conf"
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
Conflicts: $CONFLICTS
Homepage: https://github.com/Open-Less/openless
EOF
if [ "$edition" = ui ]; then
  install -m755 "$POST_INSTALL" "$DEB_ROOT/DEBIAN/postinst"
  install -m755 "$POST_INSTALL" "$DEB_ROOT/DEBIAN/postrm"
fi
bash "$LINUX_ROOT/scripts/check-system-libs.sh" "$DEB_ROOT"
if [ "$FORMATS" != rpm ]; then
  deb_build=(--build --root-owner-group)
  if [ "$FAST_PACKAGE" = 1 ]; then deb_build=(-Zzstd -z1 "${deb_build[@]}"); fi
  dpkg-deb "${deb_build[@]}" "$DEB_ROOT" \
    "$OUTPUT/${ARTIFACT_NAME}-${VERSION}-x86_64.deb"
fi

# ── rpm ─────────────────────────────────────────────────────────────────────
if [ "$FORMATS" != deb ]; then
  RPM_ROOT="$WORK/$edition/rpm-root"
  rm -rf "$RPM_ROOT"
  cp -a "$DEB_ROOT" "$RPM_ROOT"
  rm -rf "$RPM_ROOT/DEBIAN"
  bash "$LINUX_ROOT/scripts/check-system-libs.sh" "$RPM_ROOT"
  if [ "$edition" = ui ]; then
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
$(if [ "$FAST_PACKAGE" = 1 ]; then printf '%%define _binary_payload w1.gzdio'; fi)
Requires: $RPM_DEPENDS
$RPM_RECOMMENDS
Conflicts: $CONFLICTS
%description
OpenLess Linux $edition edition: voice dictation and writing assistant.
%prep
%build
%install
rm -rf %{buildroot}
mkdir -p %{buildroot}
cp -a $RPM_ROOT/. %{buildroot}/
%files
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
