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
      fcitx5-devel qt6-qtbase-devel qt6-qtdeclarative-devel qt6-qtwebengine-devel \
      qt6-qtwayland-devel layer-shell-qt-devel gtk4-devel webkitgtk6.0-devel \
      gtk4-layer-shell-devel libsoup3-devel rpm-build
    # Fedora 43's distro Rust predates the workspace MSRV. Use the same stable
    # toolchain as CI, but install and execute it inside Fedora (not on Ubuntu).
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o /tmp/rustup-init.sh
    sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain stable
    export PATH="$HOME/.cargo/bin:$PATH"
    rustc --version
    # Never reuse Ubuntu native objects or binaries: even Rust can acquire a newer
    # glibc/libstdc++ symbol requirement through native dependencies and build.rs.
    export CARGO_TARGET_DIR=/build/target
    export OPENLESS_FCITX5_PLUGIN_ROOT=/build/fcitx5-plugin
    export OPENLESS_PACKAGE_OUTPUT=/build/packages
    unset OPENLESS_HOST_BINARY OPENLESS_QT_BINARY OPENLESS_GTK_BINARY OPENLESS_EGUI_BINARY
    package_source=/src
    if [ "${OPENLESS_DESKTOP_UI:-qt}" = egui ]; then
      dnf install -y --setopt=max_parallel_downloads=10 nodejs fontconfig-devel \
        mesa-libGL-devel mesa-libEGL-devel libXcursor-devel libXi-devel libXrandr-devel
      package_source=/build/source
      mkdir -p "$package_source"
      tar -C /src --exclude=target --exclude=node_modules --exclude=.git --exclude=build \
        -cf - VERSION openless-all | tar -C "$package_source" -xf -
    fi
    bash "$package_source/openless-all/linux/scripts/package-linux-qt.sh" --formats rpm
    cp "$OPENLESS_PACKAGE_OUTPUT"/*.rpm "$OPENLESS_PACKAGE_OUTPUT/SHA256SUMS" /artifacts/
    ;;
  verify)
    # This container has no compiler, development libraries or build artifacts.
    # dnf performs a real RPM transaction with dependency resolution; no --nodeps.
    export OPENLESS_PACKAGE_OUTPUT=/artifacts
    dnf install -y --setopt=max_parallel_downloads=10 /artifacts/*.rpm file binutils findutils diffutils \
      cpio desktop-file-utils appstream gtk4 webkitgtk6.0 gtk4-layer-shell libsoup3
    bash /src/openless-all/linux/scripts/verify-linux-host-packages.sh --formats rpm
    /usr/bin/openless --version
    /usr/bin/openless --help
    # Run the real Rust executable, not just the shell launcher's metadata path.
    /usr/lib/openless/openless-linux-web --ctl --help
    # Qt has no help-only mode. Smoke-check its loader in this display-less
    # container; interactive rendering/Wayland acceptance remains a separate gate.
    /lib64/ld-linux-x86-64.so.2 --list /usr/lib/openless/openless-qt
    ;;
  *) echo "Unknown mode: $MODE" >&2; exit 2 ;;
esac
