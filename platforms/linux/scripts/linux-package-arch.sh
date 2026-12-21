# Shared architecture definitions for Linux native package builds and checks.

linux_package_arch() {
  LINUX_PACKAGE_ARCH=$(uname -m)
  case "$LINUX_PACKAGE_ARCH" in
    x86_64)
      LINUX_DEB_ARCH=amd64
      LINUX_ELF_MACHINE=62
      LINUX_OTHER_PACKAGE_ARCH=aarch64
      ;;
    aarch64)
      LINUX_DEB_ARCH=arm64
      LINUX_ELF_MACHINE=183
      LINUX_OTHER_PACKAGE_ARCH=x86_64
      ;;
    *)
      echo "Unsupported Linux package architecture: $LINUX_PACKAGE_ARCH" >&2
      return 1
      ;;
  esac
  LINUX_RUST_TARGET=$LINUX_PACKAGE_ARCH-unknown-linux-gnu
  LINUX_DEB_PLUGIN=/usr/lib/$LINUX_PACKAGE_ARCH-linux-gnu/fcitx5/libopenless.so
  LINUX_RPM_PLUGIN=/usr/lib64/fcitx5/libopenless.so
}

require_native_elf() {
  local binary=$1 bytes
  local -a header
  if [[ ! -f $binary ]]; then
    echo "Missing ELF file: $binary" >&2
    return 1
  fi
  # EI_MAG, EI_CLASS, EI_DATA, EI_VERSION, e_type and e_machine in the ELF header.
  bytes=$(od -An -v -tu1 -N20 < "$binary") || return 1
  read -ra header <<< "${bytes//$'\n'/ }"
  if [[ ${#header[@]} -ne 20 ||
        "${header[*]:0:7}" != '127 69 76 70 2 1 1' ||
        ( ${header[16]} != 2 && ${header[16]} != 3 ) || ${header[17]} != 0 ||
        ${header[18]} != "$LINUX_ELF_MACHINE" || ${header[19]} != 0 ]]; then
    echo "Expected a 64-bit $LINUX_PACKAGE_ARCH ELF: $binary" >&2
    return 1
  fi
}

linux_package_basename() {
  local edition=$1 version=$2
  local label=OpenLess
  if [[ $edition == cli ]]; then label=OpenLess-CLI; fi
  printf '%s-Linux-%s-%s\n' "$label" "$version" "$LINUX_PACKAGE_ARCH"
}

retire_linux_packages() {
  # Keep artifacts built for another architecture in the same output directory.
  rm -f -- "$1"/OpenLess-{,CLI-}Linux-*-"$LINUX_PACKAGE_ARCH".{deb,rpm} "$1"/SHA256SUMS-linux
}

write_linux_package_checksums() (
  cd "$1" || exit 1
  shopt -s nullglob
  packages=(./*.deb ./*.rpm)
  ((${#packages[@]} > 0)) || exit 1
  sha256sum "${packages[@]}" > SHA256SUMS
)
