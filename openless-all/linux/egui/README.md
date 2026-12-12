# Optional shared desktop window

The normal launcher and packages keep Qt as the default. A UI package built with
`OPENLESS_DESKTOP_UI=egui` additionally installs `/usr/lib/openless/openless-egui`.
At runtime, `OPENLESS_DESKTOP_UI=egui openless` selects that helper only when Qt
owns the backend. GTK, CLI and explicit headless startup do not select it.

Qt keeps the single-instance endpoint, tray-event handling and existing auxiliary
windows. Main-window requests use one Qt function and a private QProcess stdin
pipe to the Rust backend. The backend consumes each complete request once and
delegates process ownership, focus and paginated history to `NativeWindow`.
`--minimized` does not start the helper. A missing/non-executable helper or a
synchronous spawn failure falls back to the Qt main window. Diagnostic
`OPENLESS_HOST_URL` connections also keep the Qt main window.

The helper is an independent Cargo workspace. It enables eframe 0.37.0 Glow,
X11 and Wayland and calls `openless_desktop_ui::run`. Its protocol uses stdin and
stdout. Diagnostics go to stderr. System fonts are discovered through
fontconfig, with bundled eframe fonts retained as fallbacks. Install Noto CJK for
Chinese, Japanese and Korean coverage.

The renderer uses the existing Linux dispatch and permission checks. Command
authorization, including refusal of raw credential reads, belongs to the shared
bridge's exact command allowlist. Linux does not maintain a second command list.
Credential writes keep the existing host wallet checks. No renderer request is
promoted to a native focus proof.

## Cloud validation

Run only in an isolated Linux CI source tree with the usual Linux package build
dependencies, Rust 1.99+ and Node.js 22.6+ available. No local Mac build is needed.
The first helper build generates its independent `Cargo.lock`; retain that lock
with the report for reproducibility. Subsequent builds use `--locked`.

```bash
verification_root=$(mktemp -d)
report_root=${OPENLESS_REPORT_DIR:?set an absolute directory for reports and packages}
mkdir -p "$report_root"
trap 'rm -rf -- "$verification_root"' EXIT
export CARGO_TARGET_DIR="$verification_root/target"
export OPENLESS_FCITX5_PLUGIN_ROOT="$verification_root/fcitx5"
export OPENLESS_PACKAGE_OUTPUT="$verification_root/packages"
export OPENLESS_DESKTOP_UI=egui
export OPENLESS_LINUX_VERSION="$(node --input-type=module -e '
  import { readLinuxPackageVersion } from "./scripts/cicd/lib/platforms/linux.mjs";
  console.log(readLinuxPackageVersion());')"

cargo test --locked --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-web desktop::tests -- --test-threads=1 \
  >"$report_root/desktop-tests.log" 2>&1
bash openless-all/linux/scripts/build-linux-packages.sh deb \
  >"$report_root/package-deb.log" 2>&1
cp "$OPENLESS_PACKAGE_OUTPUT"/*.deb "$OPENLESS_PACKAGE_OUTPUT/SHA256SUMS" "$report_root/"
cp openless-all/linux/egui/Cargo.lock "$report_root/egui-Cargo.lock"
```

Provide the existing React bundle first: Qt auxiliary windows still use it.
For a distro-native RPM, use `build-linux-packages.sh rpm`; the build and install
checks run in separate Fedora containers and inherit `OPENLESS_DESKTOP_UI`.
To check the normal Qt package, unset `OPENLESS_DESKTOP_UI` and use a separate
output directory; its payload must not contain `openless-egui`. A CLI package
must never contain the helper, even when the variable is set.

On real X11 and Wayland sessions, verify a visible manual launch, a hidden
`--minimized` launch, tray and hotkey activation, second-instance activation,
closing and reopening the egui window, and quitting Qt with no helper left.
Verify the auxiliary capsule, Ask and voice-edit windows separately. Remove the
helper only from an extracted disposable package and confirm Qt fallback.

If the helper crashes or fails to report a first frame within 12 seconds of the
welcome message, the backend asks Qt to open its main window for the rest of the
session. Check this fallback with a missing GL driver in a disposable runner.
Wayland activation, GL-driver compatibility and font coverage require real-session
validation.
