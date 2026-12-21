# Build, CI and release guide

Local builds and GitHub Actions call [the same CLI](../../scripts/cicd/cli.mjs). Run commands from the repository root. Windows users can use `build.cmd`.

> Android and HarmonyOS are temporarily isolated from routine CI, packaging, cache warming, release promotion, and mirror distribution. Sources, shared host profiles, and manual host tests remain in the repository.

## Local workflow

See [the build guide](../../openless-all/README.md) for dependencies, isolated profiles and output paths.

```sh
./build local                    # fast host desktop build (debug, no packaging)
./build local --run              # build and launch with an isolated local identity
./build local ios                # iOS Simulator build (no IPA)
./build version check
./build impact --base WORKTREE
./build check macos
./build check windows
./build check linux --no-package
./build check ios
./build check capsule
```

Run the platform checks on the corresponding OS. The desktop checks build the GPUI binary from the locked Cargo dependency graph. [The desktop build gate](../../scripts/cicd/lib/platforms/desktop.mjs) rejects legacy renderers linked to that binary. The separate capsule check compiles the shared renderer and runs the common behavior checks.

```sh
./build macos --mode fast --smoke
./build windows --mode fast --smoke
./build linux
./build ios
./build all --cloud --wait --download ./artifacts   # every active platform on GitHub Actions
```

Use `--dry-run` to inspect the commands. The fast profile skips ThinLTO. Use release mode to evaluate the shipping build. The Windows installer check changes the installed application on its runner, so run it in a disposable Windows environment. `./build local` is the quick iteration path; the package commands above remain the source of release artifacts.

## Branch verification and packages

The [CI workflow](../../.github/workflows/ci.yml) computes affected platforms from the changed paths, Cargo dependencies and directly included host files. Android and HarmonyOS are isolated from routine CI and packaging. Select `desktop` to check macOS, Windows, Linux and shared capsule behavior. Shared Core tests and lints, Linux host contracts, and iOS checks run as separate parallel jobs when their inputs are affected; the frontend bundle and its contract suite share one job.

```sh
gh workflow run ci.yml --ref "$(git branch --show-current)" -f platform=desktop
./build macos-aarch64 --cloud --wait --download ./artifacts
./build macos-x86_64 --cloud --smoke
./build windows --cloud --smoke
./build linux --cloud --reuse --wait
./build ios --cloud
```

Cloud builds use the current remote branch unless `--ref` is supplied. Linux reuse selects a successful run for the same commit with downloadable packages. A manual branch build produces workflow artifacts. It leaves public releases unchanged.

The [native acceptance action](../../.github/actions/smoke-desktop/action.yml) uses the executable built by the job. Linux exercises the installed DEB in private X11 and Wayland sessions, including AT-SPI, disabled-Ask focus rejection, window restoration and capsule focus. Windows checks the rendered confirmation control, monitor work area and onboarding through UI Automation. macOS assembles and verifies an application bundle. For DMG or installer validation, request a [Build](../../.github/workflows/build.yml) with smoke checks.

## Versions and release channels

[VERSION](../../VERSION) is the canonical application version. [Version tooling](../../scripts/cicd/lib/version.mjs) synchronizes the npm, platform configuration, Cargo and lockfile entries. The shared [package revision](../../openless-all/linux/host/package-revision) also affects Linux packages.

```sh
./build version sync
./build version check
```

Use `./scripts/bump-version.sh <version>` to change the version. Add `--bump-revision` when incrementing the package revision. Review the manifest changes together. Existing tags retain the `v<version>-tauri` format for channel and updater compatibility.

| Workflow | Responsibility |
| --- | --- |
| [CI](../../.github/workflows/ci.yml) | Verify versions, select affected desktop/frontend/iOS jobs, validate Linux host and shared Core contracts, and enforce the final gate (Android and HarmonyOS paused). |
| [Build](../../.github/workflows/build.yml) | Build selected desktop or iOS branch packages, warm desktop caches and supply artifacts to release jobs. |
| [Linux packages](../../.github/workflows/linux-packages.yml) | Produce and verify Ubuntu DEB and Fedora RPM payloads and checksums. CI validation packages compile unoptimized while published builds keep the full release profile. |
| [Release](../../.github/workflows/release.yml) | Validate the immutable tag and source ancestry, prepare the draft, verify desktop signatures and assemble release assets. |
| [Distribute](../../.github/workflows/distribute.yml) | Mirror published desktop releases, update the Homebrew cask and maintain caches. |
| [iOS development](../../.github/workflows/ios-dev-ipa.yml) | Run iOS tests and package the unsigned device IPA. |

## Integrity and caching

- The [Rust action](../../.github/actions/setup-rust/action.yml) separates the desktop workspace, Linux audio workspace and iOS targets. Node dependency caches use a lockfile hash that excludes the root application version. Signing credentials remain outside dependency caches.
- Desktop installers use the existing bundle identifiers, installer metadata and per-platform version conventions. The [native notice generator](../../openless-all/desktop/scripts/notices.mjs) collects licenses from the selected target's locked runtime graph.
- Local macOS bundles may use ad hoc signing. A successful local signature check does not establish Developer ID notarization. Distribution uses the release signing configuration and verifies the app and disk image.
- Windows builds include the x64 and x86 TSF libraries. NSIS carries desktop updates. Eligible stable versions also produce MSI packages. Keep executable provenance and matching symbols with the build.
- iOS sideload builds validate deployment floors, App Group alignment, extension boundaries, SenseVoice SHA-256 and ZIP permissions before packaging the unsigned `.ipa`.
- Release promotion with `reuse_run_id` requires a completed Build for the exact tag commit and rejects paused Android/HarmonyOS package assets. Verify the installer set, updater signatures, target architectures and checksums against that commit before publication.
