#!/usr/bin/env bash
# Build each package with the target distribution's native libraries.
set -euo pipefail
app=$(cd "$(dirname "$0")/../../app" && pwd)
repo=$(cd "$app/../.." && pwd)
cd "$app"
output=${OPENLESS_PACKAGE_OUTPUT:-${CARGO_TARGET_DIR:-$app/target}/linux-host-packages}
format=${1:-all}
case "$format" in all|deb|rpm|collect) ;; *) echo "Unknown format: $format" >&2; exit 2 ;; esac
source ../linux/scripts/linux-package-arch.sh
linux_package_arch
name=$(linux_package_basename ui "${OPENLESS_LINUX_VERSION:?}")

if [[ $format == all || $format == deb ]]; then
  bash ../linux/scripts/package-linux.sh --formats deb
  bash ../linux/scripts/verify-linux-host-packages.sh --formats deb
  [[ $format != deb ]] || exit 0
fi

if [[ $format == all || $format == rpm ]]; then
  artifacts=$(mktemp -d)
  trap 'rm -rf -- "$artifacts"' EXIT
  # Persist Fedora downloads, the pinned Rust toolchain and Cargo artifacts so
  # warm RPM builds skip dnf, rustup and dependency compilation. The install
  # smoke test still runs in a fresh disposable rootfs.
  cache_root=${OPENLESS_RPM_CACHE_DIR:-$app/.cache/rpm}
  if [[ $LINUX_PACKAGE_ARCH != x86_64 ]]; then
    cache_root="$cache_root/$LINUX_PACKAGE_ARCH"
  fi
  mkdir -p "$cache_root/libdnf5" "$cache_root/dnf" "$cache_root/cargo" \
    "$cache_root/rustup" "$cache_root/target" "$cache_root/fcitx5-plugin"
  # The Fedora container runs as root; the cache restore runs as the runner
  # user. Normalize ownership so GitHub Actions can archive the tree.
  normalize_cache() {
    if [ "$(id -u)" = 0 ]; then
      chown -R --reference="$cache_root" "$cache_root"
    else
      docker run --rm -v "$cache_root:/cache" fedora:43 chown -R "$(id -u):$(id -g)" /cache
    fi
  }
  trap 'normalize_cache; rm -rf -- "$artifacts"' EXIT
  common=(--rm -v "$repo:/src:ro" \
    -v "$cache_root/libdnf5:/var/cache/libdnf5" \
    -v "$cache_root/dnf:/var/cache/dnf" \
    -e OPENLESS_LINUX_FAST="${OPENLESS_LINUX_FAST:-0}" -e OPENLESS_LINUX_CI="${OPENLESS_LINUX_CI:-0}")
  docker run "${common[@]}" -v "$artifacts:/artifacts" \
    -v "$cache_root/cargo:/root/.cargo" \
    -v "$cache_root/rustup:/root/.rustup" \
    -v "$cache_root/target:/build/target" \
    -v "$cache_root/fcitx5-plugin:/build/fcitx5-plugin" \
    -e OPENLESS_LINUX_VERSION \
    fedora:43 bash /src/openless-all/linux/scripts/fedora-host-packages.sh build
  normalize_cache
  docker run "${common[@]}" -v "$artifacts:/artifacts:ro" \
    fedora:43 bash /src/openless-all/linux/scripts/fedora-host-packages.sh verify
  test -s "$artifacts/$name.rpm"
  mkdir -p "$output"
  if [[ $format == rpm ]]; then
    retire_linux_packages "$output"
    cp "$artifacts/$name.rpm" "$output/"
    write_linux_package_checksums "$output"
    exit 0
  fi
  cp "$artifacts/$name.rpm" "$output/"
fi

if [[ $format == collect ]]; then
  inputs=${2:?expected path to verified Linux artifacts}
  mkdir -p "$output"
  for ext in deb rpm; do
    dir="$inputs/linux-$ext-verified"
    (cd "$dir" && sha256sum "./$name.$ext" | cmp - SHA256SUMS)
    cp "$dir/$name.$ext" "$output/"
  done
fi

write_linux_package_checksums "$output"
cd "$output"
sha256sum --check --strict SHA256SUMS
cp SHA256SUMS SHA256SUMS-linux
mkdir -p direct-download
for ext in deb rpm; do
  cp "$name.$ext" "direct-download/OpenLess_linux_$LINUX_PACKAGE_ARCH.$ext"
done
