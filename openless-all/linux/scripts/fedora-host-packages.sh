#!/usr/bin/env bash
# Run inside fedora:43. Build and verification use separate disposable containers.
set -euo pipefail
MODE=${1:?expected build or verify}
case "$MODE" in
  build)
    dnf install -y --setopt=install_weak_deps=False --setopt=keepcache=True --setopt=max_parallel_downloads=10 \
      gcc gcc-c++ clang clang-devel cmake make pkgconf-pkg-config curl ca-certificates \
      openssl-devel alsa-lib-devel dbus-devel pipewire-devel pulseaudio-libs-devel \
      libX11-devel libxkbcommon-devel wayland-devel xz-devel \
      fcitx5-devel libxcb-devel libxkbcommon-x11-devel fontconfig-devel \
      vulkan-loader-devel nodejs rpm-build
    # Fedora 43's distro Rust predates the workspace MSRV. Use the same stable
    # toolchain as CI, but install and execute it inside Fedora (not on Ubuntu).
    # The toolchain lives in the mounted cache, so warm runs skip the download.
    toolchain="${OPENLESS_RUST_TOOLCHAIN:-1.99.0}"
    if [ ! -x "$HOME/.cargo/bin/rustup" ]; then
      curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o /tmp/rustup-init.sh
      sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain "$toolchain"
    fi
    export PATH="$HOME/.cargo/bin:$PATH"
    if ! rustup toolchain list | grep -q "^${toolchain}"; then
      rustup toolchain install "$toolchain" --profile minimal
    fi
    rustup default "$toolchain" >/dev/null
    rustc --version
    # Never reuse Ubuntu native objects or binaries: even Rust can acquire a newer
    # glibc/libstdc++ symbol requirement through native dependencies and build.rs.
    export CARGO_TARGET_DIR=/build/target
    if [ "${OPENLESS_LINUX_FAST:-0}" = 1 ]; then
      export CARGO_PROFILE_RELEASE_LTO=false
      export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
    fi
    if [ "${OPENLESS_LINUX_CI:-0}" = 1 ]; then
      export CARGO_PROFILE_RELEASE_OPT_LEVEL=0
      export CARGO_PROFILE_RELEASE_DEBUG=0
    fi
    export OPENLESS_FCITX5_PLUGIN_ROOT=/build/fcitx5-plugin
    export OPENLESS_PACKAGE_OUTPUT=/build/packages
    unset OPENLESS_HOST_BINARY OPENLESS_DESKTOP_BINARY OPENLESS_NOTICES_DIR
    bash /src/openless-all/linux/scripts/package-linux.sh --formats rpm
    cp "$OPENLESS_PACKAGE_OUTPUT"/*.rpm "$OPENLESS_PACKAGE_OUTPUT/SHA256SUMS" /artifacts/
    ;;
  verify)
    # This container has no compiler, development libraries or build artifacts.
    # dnf performs a real RPM transaction with dependency resolution; no --nodeps.
    export OPENLESS_PACKAGE_OUTPUT=/artifacts
    dnf install -y --setopt=max_parallel_downloads=10 /artifacts/*.rpm file binutils findutils diffutils \
      cpio desktop-file-utils appstream
    bash /src/openless-all/linux/scripts/verify-linux-host-packages.sh --formats rpm
    /usr/bin/openless --version
    /usr/bin/openless --help
    /usr/lib/openless/openless --ctl --help
    /lib64/ld-linux-x86-64.so.2 --list /usr/lib/openless/openless
    ;;
  *) echo "Unknown mode: $MODE" >&2; exit 2 ;;
esac
