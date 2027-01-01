# Build and upgrade Android and HarmonyOS

Build these platforms separately from the default macOS, Windows, Linux, and iOS builds. Run the commands below from the repository root.

## Android

### Test the native host

Use JDK 21 and the SDK and NDK versions in the [Gradle app configuration](../../platforms/android/app/build.gradle.kts). The host-only Rust test does not require the Android SDK. Run the local helper to test both the Rust host and the Gradle JVM code. After an SDK or Gradle change, run the JVM test on an Android runner.

```sh
cargo test --locked --manifest-path platforms/android/rust/Cargo.toml
bash platforms/android/scripts/build-android-local.sh --check
```

Keep Gradle caches and build outputs outside the checkout. The wrapper uses `OPENLESS_CACHE_ROOT` if set, then a writable `/data-win/openless-cache`, then `${XDG_CACHE_HOME:-$HOME/.cache}/openless`. See the [Gradle cache and output checks](../../platforms/android/settings.gradle.kts).

### Stage native libraries and assemble an APK

The current [Rust host](../../platforms/android/rust/src/lib.rs) sets `readyForDistribution` to `false`. Gradle rejects that host during assembly, so the checkout supports host tests but cannot produce a finished APK. Keep that check in place.

For a distribution-ready host, use the [ABI matrix](../../platforms/android/scripts/android-abi-matrix.mjs) to match each Rust target to its Gradle ABI. Stage the Rust host library as `jniLibs/<gradle-abi>/libopenless_lib.so` in an absolute staging directory. The `arm64-v8a` stage also needs `libsherpa-onnx-c-api.so` and `libonnxruntime.so` from the [checksum-verified Sherpa-ONNX cache](../../platforms/android/scripts/sherpa-onnx-android.mjs).

Run the Rime build for each Gradle ABI you plan to package. Set `ANDROID_NDK_HOME` to the pinned NDK and put `rime_deployer` on `PATH` before using `--stage`.

```sh
python3 scripts/mobile/build-mobile-rime.py android \
	--ndk "$ANDROID_NDK_HOME" --abi arm64-v8a --stage /abs/path/to/stage
```

The script stages `libopenless_rime.so` and the matching NDK `libc++_shared.so` in `jniLibs/<gradle-abi>/`. It stages the dictionaries, schemas, manifest, version marker, and license files in `generatedAssets/rime/`, and precompiled Rime tables in `generatedAssets/rime-prebuilt/`.

```sh
bash platforms/android/scripts/build-android-local.sh \
	--assemble-debug --stage /abs/path/to/stage --abis arm64-v8a
```

The helper passes the stage through `-PopenlessNativeStage`. Gradle checks the ELF ABI, host metadata, and offline Rime files before packaging. HTML, JavaScript, and files under the asset `web/` directory cause validation to fail. To prepare smaller libraries, use [the APK staging helper](../../platforms/android/scripts/prepare-compact-apk.mjs) on a scratch copy of the Gradle file and a separate JNI output directory.

### Sign and test upgrades

Use `--assemble-release` with all four signing variables set. Keep the keystore outside the checkout and keep passwords out of source control and logs.

- `ANDROID_KEYSTORE_PATH`
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

The helper checks that the keystore exists. Gradle rejects partial signing configuration. If a CI job writes the keystore to disk, use a scratch file with mode `0600` and delete it when the job ends.

For an in-place upgrade, keep the `com.openless.app` application ID and the installed APK's signing certificate or a valid signing lineage. Increase `versionCode`, which defaults to `revision` in [`version.json`](../../version.json). A debug APK and a release APK signed with different keys cannot replace each other. Uninstalling to switch signing identities removes app-private data and AndroidKeyStore keys.

```sh
adb shell getprop ro.product.cpu.abi
adb install -r /path/to/OpenLess.apk
```

Test an upgrade on the same signed installation. Check microphone foreground service promotion on the target OEM, backgrounding, and release failures. Verify private storage, recordings, Rime learning, and AndroidKeyStore access after the upgrade and an interrupted write. Keep conflicting files, aliases, and the recovery journal intact.

The [in-app installer](../../platforms/android/kotlin/OpenLessUpdateInstaller.kt) uses a `FileProvider` and requests access to install packages if Android requires it.

## HarmonyOS

### Test the host and prepare the SDK

```sh
cargo test --locked -p openless-harmony-host
python3 platforms/harmony/scripts/test-harmony-packaging.py
```

These tests do not require the HarmonyOS SDK or JDK. Packaging needs the HarmonyOS SDK and command-line tools, including Hvigor and `ohpm`. On Linux x64, run `bash platforms/harmony/scripts/prepare-harmony-sdk.sh` to [install the pinned SDK](../../platforms/harmony/scripts/prepare-harmony-sdk.sh). For a DevEco Studio installation, set `OPENLESS_HARMONY_TOOLCHAIN` to its HarmonyOS toolchain directory. An OpenHarmony-only SDK lacks the required HarmonyOS packages. Install Python 3 and unzip. For signed packages, put Java, `keytool`, and OpenSSL on `PATH`.

```sh
rustup target add aarch64-unknown-linux-ohos
```

See [the HarmonyOS build profile](../../platforms/harmony/build-profile.json5) for SDK target requirements.

### Validate the ArkWeb bundle and package

Set `OPENLESS_HARMONY_WEB_DIST` to an independently built, standalone ArkWeb bundle for the main app. The validator checks the entry point, local resources, and OpenLess bridge contract. Run a device test to verify calls through the bridge.

```sh
export OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist
python3 platforms/harmony/scripts/harmony-web-dist.py \
	validate-dist "$OPENLESS_HARMONY_WEB_DIST" --forbid-probes
```

Choose a channel before packaging. Set `OPENLESS_HARMONY_STARTUP_PROBES=1` only for a debug build. Probes are off by default. Automatic clipboard reads are also off by default. `OPENLESS_HARMONY_CLIPBOARD_ACCESS=1` adds the permission declaration to the package. On the device, the user must grant clipboard access.

| `OPENLESS_HARMONY_CHANNEL` | Hvigor build mode | Output | Use |
| --- | --- | --- | --- |
| `none` | `debug` by default. Set `OPENLESS_HARMONY_BUILD_MODE=release` for an unsigned release-mode check. | Unsigned HAP | Package verification. Device installation requires signing. |
| `debug` | `debug` | Unsigned and signed HAPs | Sideload on a device listed in `debug.p7b`. |
| `test` | `release` | Unsigned HAP, signed HAP, and signed App Pack | AppGallery testing. Probes are forbidden. |
| `release` | `release` | Unsigned HAP, signed HAP, and signed App Pack | AppGallery production. Probes are forbidden. |

For a signed channel, keep the signing files outside the checkout. Put the channel's `.p12` keystore, `.cer` certificate, and `.p7b` profile in `OPENLESS_HARMONY_SIGNING_DIR`. Name them after the channel, such as `debug.p12`. The debug channel requires a debug profile with the target device UDID. Test and release require release profiles. Use `HARMONY_KEYSTORE_PASSWORD` and `HARMONY_KEY_PASSWORD`, or untracked `keystore-password` and `key-password` files with mode `0600`. The key password defaults to the keystore password. The alias defaults to `harmony-<channel>` and can be set with `HARMONY_KEY_ALIAS`. Keep the signing files and passwords out of source control and logs.

```sh
export OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/debug-signing
bash platforms/harmony/scripts/check-harmony-signing.sh "$OPENLESS_HARMONY_SIGNING_DIR" debug
OPENLESS_HARMONY_CHANNEL=debug bash platforms/harmony/scripts/package-harmony-hap.sh
```

For unsigned verification, run the same package script with `OPENLESS_HARMONY_CHANNEL=none`. The package script reads the root [`version.json`](../../version.json) by default. It writes packages and `SHA256SUMS` to `<output>/<channel>/<versionName>-<versionCode>/`. Set `OPENLESS_HARMONY_OUTPUT` to choose an output root. The default is `harmony/packages` under the cache root.

Use [`verify-harmony-hap.sh`](../../platforms/harmony/scripts/verify-harmony-hap.sh) to check a delivered `.hap` or `.app`. Pass the SDK path, expected version name and code, and `--channel` for the selected channel. Pass `--expected-build-mode` for the mode you packaged. Use `--allow-unsigned` when checking an unsigned HAP. Verification of signed artifacts requires Java and the SDK's `hap-sign-tool.jar`. The verifier checks the signed profile's bundle name and type.

### Install and test upgrades

Use the signed debug HAP for a local device and the signed App Pack for AppGallery. The device UDID must appear in the debug profile.

```sh
hdc file send /path/to/OpenLess_harmony_arm64-signed.hap /data/local/tmp/openless.hap
hdc shell bm install -p /data/local/tmp/openless.hap
hdc shell rm -f /data/local/tmp/openless.hap
```

For an in-place upgrade, keep the `openless.hm.com` bundle name and compatible signing certificate and profile identity. Increase `versionCode` above the installed version. Test sign-in, dictation, vocabulary, and history with disposable data before an upgrade trial. After upgrading, check the main app and keyboard separately. Verify their sandbox access, voice configuration, and Asset Store credentials.
