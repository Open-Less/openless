#!/usr/bin/env bash
# Build each package with the target distribution's native libraries.
set -euo pipefail
app=$(cd "$(dirname "$0")/../../app" && pwd)
all_root=$(cd -P -- "$app/.." && pwd)
repo=$(cd -P -- "$all_root/.." && pwd)
linux_scripts=$(cd -P -- "$all_root/linux/scripts" && pwd)
cd "$app"
output=${OPENLESS_PACKAGE_OUTPUT:-${CARGO_TARGET_DIR:-$app/target}/linux-host-packages}
format=${1:-all}
case "$format" in all|deb|rpm|collect) ;; *) echo "Unknown format: $format" >&2; exit 2 ;; esac

if [[ $format == all || $format == deb ]]; then
  bash "$linux_scripts/package-linux.sh" --formats deb
  bash "$linux_scripts/verify-linux-host-packages.sh" --formats deb
  [[ $format != deb ]] || exit 0
fi

if [[ $format == all || $format == rpm ]]; then
  artifacts=$(mktemp -d)
  trap 'rm -rf -- "$artifacts"' EXIT
  # Share signed RPM downloads, while keeping the install smoke test on a fresh rootfs.
  dnf_cache=$(docker volume create)
  trap 'docker volume rm "$dnf_cache" >/dev/null; rm -rf -- "$artifacts"' EXIT
  common=(--rm -v "$repo:/src:ro" -v "$dnf_cache:/var/cache/libdnf5")
  docker run "${common[@]}" -v "$artifacts:/artifacts" -e OPENLESS_LINUX_VERSION \
    fedora:43 bash /src/openless-all/linux/scripts/fedora-host-packages.sh build
  docker run "${common[@]}" -v "$artifacts:/artifacts:ro" \
    fedora:43 bash /src/openless-all/linux/scripts/fedora-host-packages.sh verify
  mkdir -p "$output"
  cp "$artifacts"/*.rpm "$output/"
  if [[ $format == rpm ]]; then
    cp "$artifacts/SHA256SUMS" "$output/"
    exit 0
  fi
fi

if [[ $format == collect ]]; then
  inputs=${2:?expected path to verified Linux artifacts}
  mkdir -p "$output"
  for ext in deb rpm; do
    dir="$inputs/linux-$ext-verified"
    name="OpenLess-Linux-${OPENLESS_LINUX_VERSION:?}-x86_64.$ext"
    (cd "$dir" && sha256sum "./$name" | cmp - SHA256SUMS)
    cp "$dir/$name" "$output/"
  done
fi

cd "$output"
sha256sum ./*.deb ./*.rpm > SHA256SUMS
sha256sum --check --strict SHA256SUMS
cp SHA256SUMS SHA256SUMS-linux
mkdir -p direct-download
cp "OpenLess-Linux-$OPENLESS_LINUX_VERSION-x86_64.deb" direct-download/OpenLess_linux_x86_64.deb
cp "OpenLess-Linux-$OPENLESS_LINUX_VERSION-x86_64.rpm" direct-download/OpenLess_linux_x86_64.rpm
