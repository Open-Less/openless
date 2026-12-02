#!/usr/bin/env bash
# Ubuntu builds the deb; only the React bundle is shared with the Fedora build.
set -euo pipefail
app=$(cd "$(dirname "$0")/../../app" && pwd)
repo=$(cd "$app/../.." && pwd)
cd "$app"
output=${OPENLESS_PACKAGE_OUTPUT:-${CARGO_TARGET_DIR:-$app/target}/linux-host-packages}
bash ../linux/scripts/package-linux-qt.sh --formats deb
bash ../linux/scripts/verify-linux-host-packages.sh --formats deb

artifacts=$(mktemp -d)
trap 'rm -rf -- "$artifacts"' EXIT
docker run --rm -v "$repo:/src:ro" -v "$artifacts:/artifacts" -e OPENLESS_LINUX_VERSION \
  fedora:43 bash /src/openless-all/linux/scripts/fedora-host-packages.sh build
docker run --rm -v "$repo:/src:ro" -v "$artifacts:/artifacts:ro" \
  fedora:43 bash /src/openless-all/linux/scripts/fedora-host-packages.sh verify
cp "$artifacts"/*.rpm "$output/"

cd "$output"
sha256sum ./*.deb ./*.rpm > SHA256SUMS
sha256sum --check --strict SHA256SUMS
cp SHA256SUMS SHA256SUMS-linux
mkdir -p direct-download
cp "OpenLess-Linux-$OPENLESS_LINUX_VERSION-x86_64.deb" direct-download/OpenLess_linux_x86_64.deb
cp "OpenLess-Linux-$OPENLESS_LINUX_VERSION-x86_64.rpm" direct-download/OpenLess_linux_x86_64.rpm
