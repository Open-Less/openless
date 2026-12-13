#!/usr/bin/env bash
# Validate uploaded UI and/or CLI edition artifacts, without a desktop session.
set -euo pipefail
APP_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../app" && pwd)
TARGET_DIR=${CARGO_TARGET_DIR:-"$APP_ROOT/target"}
OUTPUT=${OPENLESS_PACKAGE_OUTPUT:-"$TARGET_DIR/linux-host-packages"}
EDITION=auto
FORMATS=all
while (($#)); do
  case "$1" in
    --edition)
      [ "$#" -ge 2 ] || { echo '--edition requires cli, ui, all, or auto' >&2; exit 2; }
      EDITION=$2; shift 2 ;;
    --edition=*) EDITION=${1#*=}; shift ;;
    --formats)
      [ "$#" -ge 2 ] || { echo '--formats requires deb, rpm, or all' >&2; exit 2; }
      FORMATS=$2; shift 2 ;;
    --formats=*) FORMATS=${1#*=}; shift ;;
    --help|-h) echo 'Usage: verify-linux-host-packages.sh [--edition cli|ui|all|auto] [--formats deb|rpm|all]'; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done
case "$EDITION" in cli|ui|all|auto) ;; *) echo "Invalid edition: $EDITION" >&2; exit 2 ;; esac
case "$FORMATS" in deb|rpm|all) ;; *) echo "Invalid formats: $FORMATS" >&2; exit 2 ;; esac
shopt -s nullglob
debs=("$OUTPUT"/*.deb)
rpms=("$OUTPUT"/*.rpm)
appimages=("$OUTPUT"/*.AppImage)
test "${#appimages[@]}" -eq 0
case "$EDITION" in
  cli|ui) count=1 ;;
  all) count=2 ;;
  auto)
    if [ "$FORMATS" = rpm ]; then count=${#rpms[@]}; else count=${#debs[@]}; fi
    test "$count" -ge 1; test "$count" -le 2 ;;
esac
if [ "$FORMATS" = rpm ]; then test "${#debs[@]}" -eq 0; else test "${#debs[@]}" -eq "$count"; fi
if [ "$FORMATS" = deb ]; then test "${#rpms[@]}" -eq 0; else test "${#rpms[@]}" -eq "$count"; fi
artifact_count=$((${#debs[@]} + ${#rpms[@]}))
test -s "$OUTPUT/SHA256SUMS"
test "$(wc -l < "$OUTPUT/SHA256SUMS")" -eq "$artifact_count"
expected_files=$((artifact_count + 1))
[ ! -f "$OUTPUT/SHA256SUMS-linux" ] || expected_files=$((expected_files + 1))
actual_files=$(find "$OUTPUT" -maxdepth 1 \( -type f -o -type l \) | wc -l)
test "$actual_files" -eq "$expected_files"
(
  cd "$OUTPUT"
  # Check exact manifest membership as well as digests (no duplicate/extra paths).
  diff -u <(printf '%s\n' ./*.deb ./*.rpm | sort) <(awk '{print $2}' SHA256SUMS | sort)
  sha256sum --check --strict SHA256SUMS
)

WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT
mkdir -p "$WORK/rpmdb"
gui_pattern='qt[0-9]?|gtk|webengine|webkit|fcitx|layer.?shell|libx11|libwayland'
reject_matches() {
  if grep -Eqi "$1" <<< "$2"; then
    printf 'Forbidden dependency or payload match (%s):\n%s\n' "$1" "$2" >&2
    return 1
  fi
}
check_elf() {
  local binary=$1 deps
  file -L "$binary" | grep -q 'ELF 64-bit.*x86-64'
  deps=$(ldd "$binary")
  reject_matches 'not found|wry|tauri' "$deps"
  if [ "${2:-}" = cli ]; then
    reject_matches "$gui_pattern" "$deps"
  elif [ "${2:-}" = qt ]; then
    reject_matches 'libQt5|libLayerShellQtInterface\.so\.5|webkit' "$deps"
  elif [ "${2:-}" = gtk ]; then
    grep -qi 'webkitgtk' <<< "$deps"
  elif [ "${2:-}" = egui ]; then
    reject_matches 'webkit|webengine|libQt' "$deps"
  else
    reject_matches 'webkit' "$deps"
  fi
}

check_common() {
  local root=$1 edition=$2
  test -x "$root/usr/bin/openless"
  test -x "$root/usr/lib/openless/openless-linux-web"
  check_elf "$root/usr/lib/openless/openless-linux-web" cli
  test "$("$root/usr/bin/openless" --version)" = "OpenLess $DEB_VERSION"
  test "$(< "$root/usr/share/openless/edition")" = "$edition"
  "$root/usr/bin/openless" --help | grep -q 'Default frontend: qt'
}

check_cli() {
  local root=$1 path
  # Exact payload allowlist: also catches React assets, .desktop files, icons,
  # Qt/GTK shells, IME plugins and symlinks hidden anywhere else in the package.
  while IFS= read -r -d '' path; do
    case "${path#"$root"}" in
      /usr/bin/openless|/usr/lib/openless/openless-linux-web|/usr/share/openless/version|/usr/share/openless/edition)
        test -f "$path"; test ! -L "$path" ;;
      *) echo "Forbidden CLI payload: $path" >&2; return 1 ;;
    esac
  done < <(find "$root" -mindepth 1 ! -type d -print0)
  test ! -d "$root/usr/lib/openless/web"
  test ! -d "$root/usr/share/applications"
  test ! -d "$root/usr/share/fcitx5"
}

check_ui() {
  local root=$1 plugin=$2
  test -s "$root/usr/lib/openless/web/dist/index.html"
  test -s "$root/usr/share/fcitx5/addon/openless.conf"
  test -s "$root$plugin"
  local hash
  hash=$(sha256sum "$root$plugin" | cut -d' ' -f1)
  grep -Eq "^openless [^ ]+ fcitx5-addon-sha256 $hash$" "$root/usr/share/openless/fcitx5-addon.sha256"
  for size in 32x32 64x64 128x128 256x256 512x512; do
    test -s "$root/usr/share/icons/hicolor/$size/apps/openless.png"
  done
  desktop-file-validate "$root/usr/share/applications/openless.desktop"
  appstreamcli validate --no-net "$root/usr/share/metainfo/top.openless.OpenLess.metainfo.xml"
  check_elf "$root/usr/lib/openless/openless-qt" qt
  check_elf "$root/usr/lib/openless/openless-gtk" gtk
  if [ "${OPENLESS_DESKTOP_UI:-egui}" = egui ]; then
    test -x "$root/usr/lib/openless/openless-egui"
    check_elf "$root/usr/lib/openless/openless-egui" egui
    grep -aq 'OPENLESS_DESKTOP_UI=egui' "$root/usr/lib/openless/openless-linux-web"
    grep -aq 'OPENLESS_DESKTOP_SHOW' "$root/usr/lib/openless/openless-qt"
    grep -aq 'OPENLESS_DESKTOP_SHOW' "$root/usr/lib/openless/openless-gtk"
  else
    test ! -e "$root/usr/lib/openless/openless-egui"
  fi
  check_elf "$root$plugin"
  if [ "$FORMATS" = rpm ]; then
    readelf -d "$root/usr/lib/openless/openless-qt" | grep -Fq '[libLayerShellQtInterface.so.6]'
  fi
}

declare -A seen=()
for deb in "${debs[@]}"; do
  name=$(dpkg-deb --field "$deb" Package)
  case "$name" in openless-cli) edition=cli ;; openless) edition=ui ;; *) echo "Unknown package: $name" >&2; exit 1 ;; esac
  test -z "${seen[$edition]:-}"
  seen[$edition]=1
  case "$EDITION" in cli|ui) test "$EDITION" = "$edition" ;; esac
  DEB_VERSION=$(dpkg-deb --field "$deb" Version)
  root="$WORK/$edition"
  mkdir -p "$root/deb" "$root/rpm"
  dpkg-deb --extract "$deb" "$root/deb"
  check_common "$root/deb" "$edition"
  DEB_DEPENDS=$(dpkg-deb --field "$deb" Depends Recommends Suggests Pre-Depends)
  if [ "$edition" = cli ]; then
    reject_matches "$gui_pattern" "$DEB_DEPENDS"
    check_cli "$root/deb"
    dpkg-deb --control "$deb" "$root/control"
    test ! -e "$root/control/postinst"
    test ! -e "$root/control/postrm"
  else
    grep -Fq 'fcitx5' <<< "$DEB_DEPENDS"
    grep -Fq 'libqt6webenginecore6' <<< "$DEB_DEPENDS"
    reject_matches 'liblayershellqtinterface5' "$DEB_DEPENDS"
    needed=$(readelf -d "$root/deb/usr/lib/openless/openless-qt")
    if grep -Fq '[libLayerShellQtInterface.so.6]' <<< "$needed"; then
      grep -Fq 'liblayershellqtinterface6' <<< "$DEB_DEPENDS"
    else
      reject_matches 'liblayershellqtinterface6|layer-shell-qt' "$DEB_DEPENDS"
    fi
    check_ui "$root/deb" /usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so
  fi

  printf 'PASS: %s deb payload, ELF dependencies, version and SHA-256\n' "$name"
done

seen=()
for rpm_file in "${rpms[@]}"; do
  name=$(rpm --dbpath "$WORK/rpmdb" -qp --queryformat '%{NAME}' "$rpm_file")
  case "$name" in openless-cli) edition=cli ;; openless) edition=ui ;; *) echo "Unknown package: $name" >&2; exit 1 ;; esac
  test -z "${seen[$edition]:-}"
  seen[$edition]=1
  case "$EDITION" in cli|ui) test "$EDITION" = "$edition" ;; esac
  root="$WORK/$edition"
  mkdir -p "$root/rpm"
  RPM_FILES=$(rpm --dbpath "$WORK/rpmdb" -qlp "$rpm_file")
  # Never own system shared directories (Fedora filesystem-package conflicts).
  reject_matches '^/(|usr|usr/bin|usr/sbin|usr/lib|usr/lib64|usr/share|etc)$' "$RPM_FILES"
  (cd "$root/rpm" && rpm2cpio "$rpm_file" | cpio -idm --quiet)
  DEB_VERSION=$(< "$root/rpm/usr/share/openless/version")
  DEB_VERSION=${DEB_VERSION#OpenLess }
  check_common "$root/rpm" "$edition"
  RPM_DEPENDS=$(rpm --dbpath "$WORK/rpmdb" -qp --requires "$rpm_file")
  if [ "$edition" = cli ]; then
    RPM_WEAK_DEPENDS=$(rpm --dbpath "$WORK/rpmdb" -qp --recommends --suggests "$rpm_file")
    reject_matches "$gui_pattern" "$RPM_DEPENDS $RPM_WEAK_DEPENDS"
    check_cli "$root/rpm"
  else
    grep -Fq 'fcitx5' <<< "$RPM_DEPENDS"
    grep -Fq 'qt6-qtwebengine' <<< "$RPM_DEPENDS"
    check_ui "$root/rpm" /usr/lib64/fcitx5/libopenless.so
    if [ "$FORMATS" = rpm ]; then
      grep -Fq 'libLayerShellQtInterface.so.6()(64bit)' <<< "$RPM_DEPENDS"
      reject_matches 'libLayerShellQtInterface\.so\.5' "$RPM_DEPENDS"
    fi
  fi
  if [ "$FORMATS" = all ]; then
    # Native binaries differ across distro toolchains; only compare portable files.
    cmp "$root/deb/usr/bin/openless" "$root/rpm/usr/bin/openless"
    cmp "$root/deb/usr/share/openless/version" "$root/rpm/usr/share/openless/version"
  fi
  printf 'PASS: %s rpm payload, ELF dependencies, version and SHA-256\n' "$name"
done
