#!/usr/bin/env bash
# Validate uploaded UI and/or CLI edition artifacts, without a desktop session.
set -euo pipefail
REPO_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
TARGET_DIR=${CARGO_TARGET_DIR:-"$REPO_ROOT/target"}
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
source "$REPO_ROOT/platforms/linux/scripts/linux-package-arch.sh"
linux_package_arch
shopt -s nullglob
debs=("$OUTPUT"/OpenLess-{,CLI-}Linux-*-"$LINUX_PACKAGE_ARCH".deb)
rpms=("$OUTPUT"/OpenLess-{,CLI-}Linux-*-"$LINUX_PACKAGE_ARCH".rpm)
# Keep exact checksum coverage for co-located foreign packages, whose ELF
# dependencies can only be verified by this script on their native host.
foreign=("$OUTPUT"/OpenLess-{,CLI-}Linux-*-"$LINUX_OTHER_PACKAGE_ARCH".{deb,rpm})
artifacts=("$OUTPUT"/*.deb "$OUTPUT"/*.rpm)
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
artifact_count=$((${#debs[@]} + ${#rpms[@]} + ${#foreign[@]}))
test "${#artifacts[@]}" -eq "$artifact_count"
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
  require_native_elf "$binary"
  deps=$(ldd "$binary")
  reject_matches 'not found|wry|tauri' "$deps"
  if [ "${2:-}" = cli ]; then
    reject_matches "$gui_pattern" "$deps"
  else
    reject_matches 'qt[56]|webkit|webengine|libgtk' "$deps"
  fi
}

check_package_arch() {
  local path=$1 actual=$2 expected=$3
  if [[ $actual != "$expected" ]]; then
    echo "Expected package architecture $expected, found $actual: $path" >&2
    return 1
  fi
}

check_common() {
  local root=$1 edition=$2
  test -x "$root/usr/bin/openless"
  if [ "$edition" = cli ]; then
    test -x "$root/usr/lib/openless/openless-cli"
    check_elf "$root/usr/lib/openless/openless-cli" cli
  else
    test -x "$root/usr/lib/openless/openless"
    check_elf "$root/usr/lib/openless/openless"
  fi
  test "$("$root/usr/bin/openless" --version)" = "OpenLess $DEB_VERSION"
  test "$(< "$root/usr/share/openless/edition")" = "$edition"
  "$root/usr/bin/openless" --help | grep 'Desktop renderer: GPUI' >/dev/null
}

check_cli() {
  local root=$1 path
  # Exact payload allowlist: also catches React assets, .desktop files, icons,
  # Qt/GTK shells, IME plugins and symlinks hidden anywhere else in the package.
  while IFS= read -r -d '' path; do
    case "${path#"$root"}" in
      /usr/bin/openless|/usr/lib/openless/openless-cli|/usr/share/openless/version|/usr/share/openless/edition)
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
  test ! -e "$root/usr/lib/openless/web"
  test ! -e "$root/usr/lib/openless/openless-cli"
  test -s "$root/usr/share/doc/openless/THIRD-PARTY.txt"
  test -s "$root/usr/share/doc/openless/LICENSE"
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
  check_elf "$root$plugin"
}

declare -A seen=()
for deb in "${debs[@]}"; do
  name=$(dpkg-deb --field "$deb" Package)
  case "$name" in openless-cli) edition=cli ;; openless) edition=ui ;; *) echo "Unknown package: $name" >&2; exit 1 ;; esac
  test -z "${seen[$edition]:-}"
  seen[$edition]=1
  case "$EDITION" in cli|ui) test "$EDITION" = "$edition" ;; esac
  DEB_VERSION=$(dpkg-deb --field "$deb" Version)
  check_package_arch "$deb" "$(dpkg-deb --field "$deb" Architecture)" "$LINUX_DEB_ARCH"
  test "${deb##*/}" = "$(linux_package_basename "$edition" "$DEB_VERSION").deb"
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
    # IBus Python bindings are hard dependencies of the UI package, never weak ones.
    dpkg-deb --field "$deb" Depends | grep -Fq 'gir1.2-ibus-1.0'
    dpkg-deb --field "$deb" Depends | grep -Fq 'python3-gi'
    grep -Fq 'libvulkan1' <<< "$DEB_DEPENDS"
    reject_matches 'webengine|webkit|layershellqt' "$DEB_DEPENDS"
    check_ui "$root/deb" "$LINUX_DEB_PLUGIN"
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
  check_package_arch "$rpm_file" \
    "$(rpm --dbpath "$WORK/rpmdb" -qp --queryformat '%{ARCH}' "$rpm_file")" "$LINUX_PACKAGE_ARCH"
  root="$WORK/$edition"
  mkdir -p "$root/rpm"
  RPM_FILES=$(rpm --dbpath "$WORK/rpmdb" -qlp "$rpm_file")
  # Never own system shared directories (Fedora filesystem-package conflicts).
  reject_matches '^/(|usr|usr/bin|usr/sbin|usr/lib|usr/lib64|usr/share|etc)$' "$RPM_FILES"
  (cd "$root/rpm" && rpm2cpio "$rpm_file" | cpio -idm --quiet)
  DEB_VERSION=$(< "$root/rpm/usr/share/openless/version")
  DEB_VERSION=${DEB_VERSION#OpenLess }
  test "${rpm_file##*/}" = "$(linux_package_basename "$edition" "$DEB_VERSION").rpm"
  check_common "$root/rpm" "$edition"
  RPM_DEPENDS=$(rpm --dbpath "$WORK/rpmdb" -qp --requires "$rpm_file")
  if [ "$edition" = cli ]; then
    RPM_WEAK_DEPENDS=$(rpm --dbpath "$WORK/rpmdb" -qp --recommends --suggests "$rpm_file")
    reject_matches "$gui_pattern" "$RPM_DEPENDS $RPM_WEAK_DEPENDS"
    check_cli "$root/rpm"
  else
    grep -Fq 'fcitx5' <<< "$RPM_DEPENDS"
    grep -Fq 'vulkan-loader' <<< "$RPM_DEPENDS"
    grep -Fq 'ibus-libs' <<< "$RPM_DEPENDS"
    grep -Fq 'python3-gobject' <<< "$RPM_DEPENDS"
    reject_matches 'webengine|webkit|layershellqt' "$RPM_DEPENDS"
    check_ui "$root/rpm" "$LINUX_RPM_PLUGIN"
  fi
  if [ "$FORMATS" = all ]; then
    # Native binaries differ across distro toolchains; only compare portable files.
    cmp "$root/deb/usr/bin/openless" "$root/rpm/usr/bin/openless"
    cmp "$root/deb/usr/share/openless/version" "$root/rpm/usr/share/openless/version"
  fi
  printf 'PASS: %s rpm payload, ELF dependencies, version and SHA-256\n' "$name"
done
