# Build OpenLess

[简体中文](building.zh.md) · [Documentation](../index.md) · [CI and releases](cicd-and-releasing.md)

## Desktop development

Run commands at the repository root. Use Node.js 22 or later with npm and Python 3. Install Rust through rustup so [rust-toolchain.toml](../../rust-toolchain.toml) selects the compiler and tools. The default build does not need the service submodules.

| Host | Additional tools |
| --- | --- |
| macOS 14 or later | Command Line Tools with Swift. For iOS, install Xcode and the device or simulator SDK. |
| Windows | Developer PowerShell, Visual Studio C++ tools for x64 and x86, and the Windows SDK. Replace `./build` with `.\build.cmd`. |
| Linux | CMake, a Vulkan driver and the [native development packages](../../.github/actions/setup-linux-deps/action.yml), including Fcitx5 for desktop packages. |

### Run a local build

Run `./build local` to compile for this host. The last line identifies the executable. Add `--run` to launch it or `--mode fast` for an optimized build without ThinLTO. A desktop local build omits installers, IME libraries and signing.

The [local builder](../../scripts/cicd/lib/platforms/local.mjs) embeds a separate identity. The data directory name is `OpenLess Local`. The identifier is `com.openless.app.local` on macOS and Windows, or `top.openless.linux.local` on Linux. To isolate another instance, set **both** `OPENLESS_BUNDLE_ID` and `OPENLESS_APP_DIR_NAME` before compiling. On Linux, `OPENLESS_DATA_DIR` also selects the runtime data directory. A direct `cargo run` does not set the local identity for you.

Desktop builds use `apps/desktop/target` or `apps/desktop/linux/target` unless you set `CARGO_TARGET_DIR`. See [local cache limits](cicd-and-releasing.md#local-cache) before sharing a cache between checkouts.

### Verify a change

```sh
./build version check
./build impact --base WORKTREE --jobs
./build check contracts
./build check core
./build check arch --structural-only
```

Inspect the planned platforms, then run the matching check on its host. Use `./build check macos`, `./build check windows`, `./build check linux --no-package` or `./build check ios`. For the recording overlay, use `./build check capsule`. See [CI checks](cicd-and-releasing.md#checks) for dependencies and limits.

For UI changes, exercise the affected action in the running app. Test keyboard navigation at each scale. Restart to check persistence. For a dictation change, check cancellation and the destination app's focus as well as the resulting text.

Linux GUI tests require the [smoke test packages](../../.github/actions/smoke-desktop/action.yml), including Xvfb and Noto CJK for the long transcript. Use the [isolated desktop checks](../../.agents/skills/verify-openless/SKILL.md) to drive the controls.

### iOS simulator smoke tests

On Apple silicon with Xcode 27 and an installed iOS 17+ runtime for iPhone 15 Pro, run `python3 apps/ios/scripts/test-simulator.py`. It builds the simulator app and runs six tests on a new simulator. They cover Core startup recovery, vocabulary snapshots, correction and history sync, cancellation, microphone permission denial and swiping back from account settings. The [script](../../apps/ios/scripts/test-simulator.py) checks each result, deletes only that simulator and leaves the local `.xcresult` in `apps/ios/Artifacts/`.

For the [iOS Dev IPA](../../.github/workflows/ios-dev-ipa.yml) workflow, enable `simulator_smoke` on a manual run to add these tests after `./build check ios`. Success continues to the normal unsigned IPA build and artifact upload. Use the local command for smoke tests alone.

To run the full [app and UI suite](../../apps/ios/scripts/test.sh), use a dedicated QA simulator with OpenLess installed, its keyboard enabled and Chinese selected. After `./build local ios`, set `IOS_SIMULATOR_ID` to its UDID and run `bash apps/ios/scripts/test.sh all`. The live microphone and SenseVoice cases require microphone permission and a local model respectively.

## Packages

Run `./build test macos`, `./build test windows`, `./build test linux` or `./build test ios` on a matching host to check and package. Use `./build macos`, `./build windows`, `./build linux` or `./build ios` for packaging alone. Find local outputs in [artifact folders](cicd-and-releasing.md#artifact-folders).

- macOS builds a DMG and updater bundle for the host architecture. Without a Developer ID, local signing is ad hoc. The package command only installs when requested.
- Windows packages the x86 and x64 TSF libraries. Beta uses NSIS. Eligible stable versions also produce MSI. Test installation in an elevated shell on a disposable VM, using a location that administrators control such as Program Files.
- Linux produces DEB and RPM packages. The desktop edition includes the Fcitx5 addon. The CLI edition shares the backend. See the [Linux guide](../linux-cli-and-fallbacks.md#local-speech-recognition) for headless mode and local speech recognition.
- On a Mac, `./build local ios` builds the simulator app. `./build ios` produces an unsigned device IPA. See [keyboard sources](../../apps/ios/KEYBOARD.md) and [external materials](../../apps/ios/MATERIALS.md).

Android and HarmonyOS distribution builds remain paused. For host verification and the requirements for signing or upgrading, see [Android](../../platforms/android/README.md), [HarmonyOS](../../platforms/harmony/README.md) and [mobile builds](future-platforms.md).

The desktop app renders with GPUI. [Packaging](../../packaging/desktop/) still uses the Tauri CLI and the `-tauri` tag suffix for compatibility. Preserve [component credits and license files](../ATTRIBUTION.md) in distributed packages.
