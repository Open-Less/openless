# Build, CI and release guide

Local builds and GitHub Actions call [the same CLI](../../scripts/cicd/cli.mjs). Run commands from the repository root. Windows users can use `build.cmd`.

> Android and HarmonyOS are temporarily isolated from routine CI, packaging, cache warming, release promotion, and mirror distribution. Sources, shared host profiles, and manual host tests remain in the repository.

## Command map

| Goal | Command | Output |
| --- | --- | --- |
| Fast host build for daily iteration | `./build local` | host binary in target cache |
| Run host platform checks + build its artifact | `./build test <platform>` or `./build test-<platform>` | `artifacts/<platform>/` |
| Build one platform package locally | `./build <platform>` | `artifacts/<platform>/` |
| Build all platform folders on GitHub Actions | `./build all` or `./build artifacts` | `artifacts/macos`, `windows`, `linux`, `ios` |
| Run quality/unit/contract checks only | `./build check <area>` | terminal result |
| Change and sync versions | `./build version set <version>` / `version sync` | `version.json` + derived files |
| Complete release from the current commit | `./build release all` | GitHub Release (+ OSS for Beta) |
| Inspect or prune local build cache | `./build cache local [report\|prune]` | local cache report (30 GiB automatic cap) |

Use `--dry-run` with any build, test, or release command to inspect the resolved commands without executing them.

## Local workflow

See [the build guide](../../openless-all/README.md) for dependencies, isolated profiles and output paths.

```sh
./build local                    # fast host desktop build (debug, no packaging)
./build local --run              # build and launch with an isolated local identity
./build local ios                # iOS Simulator build (no IPA)
./build version check
./build impact --base WORKTREE
./build check contracts
./build check arch --structural-only
./build check macos
./build check windows
./build check linux --no-package
./build check ios
./build check capsule
```

Run platform checks on the corresponding OS. All active Rust crates share the unified root [`Cargo.toml`](../../Cargo.toml) and `Cargo.lock` (excluding `services/cloud-sync` and `services/marketplace`; default builds require no private credentials). `scripts/contracts/` holds the repository and platform contract suite run by `./build check contracts` (using `scripts/package-lock.json`). `./build check arch [--structural-only]` is the architecture gate entry wired from CI (`scripts/cicd/cli.mjs`). The desktop checks build the GPUI binary from the locked Cargo dependency graph. [The desktop build gate](../../scripts/cicd/lib/platforms/desktop.mjs) rejects legacy renderers linked to that binary. The separate capsule check compiles the shared renderer and runs the common behavior checks.

### Local build cache

Local builds keep a project-local cache budget of **30 GiB** managed by [local.mjs](../../scripts/cicd/lib/cache/local.mjs) (currently tracking `openless-all/desktop/target`, `openless-all/desktop/linux/target`, `openless-all/desktop/packaging/node_modules`, `openless-all/ios/.build`, `openless-all/ios/DerivedData*`, `openless-all/ios/CoreHost/target`, `openless-all/ios/Packages/*/.build`, `openless-all/linux/fcitx5-plugin/build`, and legacy path entries pending cleanup). Source trees, `artifacts/` deliverables, and bootstrapped iOS dependencies (`.vendor`, `.build-tools`) are never pruned.

After a successful local `./build local`, `./build test`, `./build check`, or `./build <platform>` run, the CLI measures this cache and automatically removes the least-recently-used entries when the total exceeds 30 GiB; the cache just built is preserved. `--dry-run` and CI runs skip cleanup, and `--no-cache-cleanup` disables it for one command. Set `OPENLESS_LOCAL_CACHE_LIMIT_GB` or pass `--limit-gb <n>` to override the limit.

```sh
./build cache local report            # show current local cache entries and limit
./build cache local prune             # prune down to 30 GiB
./build cache local prune --limit-gb 20
./build cache local prune --dry-run   # show what would be removed
```

The implementation lives in [local.mjs](../../scripts/cicd/lib/cache/local.mjs). GitHub Actions caches have a separate budget managed by `./build cache report|prune` (default 8 GiB) and the scheduled `distribute.yml` job.

### Single-parameter platform tests

Each platform test is a single argument that runs that platform's checks and then builds and stages the platform artifact folder. Omit `<platform>` to use the host platform, or use the one-token `test-<platform>` shorthand:

```sh
./build test macos                # checks + DMG/updater bundle -> artifacts/macos
./build test windows              # checks + NSIS/MSI/provenance -> artifacts/windows
./build test linux                # checks + DEB/RPM/checksums -> artifacts/linux
./build test ios                  # checks + unsigned device IPA -> artifacts/ios
./build test-macos                # same as ./build test macos
```

Platform test artifacts are staged into `artifacts/<platform>/` locally. CI jobs keep writing to their target paths for `actions/upload-artifact` and skip the local copy unless `OPENLESS_STAGE_ARTIFACTS=1` is set.

### Local package builds

The package commands also work locally and stage into `artifacts/<platform>/`:

```sh
./build macos --mode fast --smoke
./build windows --mode fast --smoke
./build linux
./build ios
```

## Artifact folders

`artifacts/` is untracked and uses one folder per platform. Local builds and cloud downloads share the same layout:

```text
artifacts/
  macos/       DMG, DMG signature, updater app tarball + signature
  windows/     NSIS/MSI installers + signatures, provenance JSON, PDB, TSF IME DLLs
  linux/       DEB, RPM, SHA256SUMS, SHA256SUMS-linux, direct-download aliases
  ios/         unsigned device IPA and SHA256SUMS
  manifests/   updater manifests when present
  release/     non-platform release metadata when present
```

The organizer is implemented in [artifacts.mjs](../../scripts/cicd/lib/artifacts.mjs). `./build all` and `./build artifacts [platform|all]` dispatch GitHub Actions, wait for completion, download the run artifacts into a temporary staging directory, and normalize them into the folders above:

```sh
./build all                       # all platform artifact folders in ./artifacts
./build artifacts                 # same folders-only cloud entry point
./build artifacts macos           # one platform folder
./build all --mode release        # production profile
./build all --download ./out      # custom artifact root
./build all --ref beta            # explicit branch/tag ref
```

`./build all` defaults to `fast` cloud mode, waits for the run, and downloads into `artifacts/`. Pass `--no-wait` or `--no-download` to opt out.

## Full release

`./build release all` is the simple end-to-end release command. It runs in this order:

1. Optionally updates the single version source and commits the synced files when a version or bump flag is passed.
2. Verifies `version.json` against every derived platform file.
3. Creates the `v<version>-tauri` tag at `HEAD` (or verifies an existing tag points at `HEAD`; tags are never moved) and pushes the current branch and tag.
4. Runs [release.yml](../../.github/workflows/release.yml), correlating the tag-push workflow run; when needed it dispatches `release.yml` explicitly (for example to publish a full Beta or repair an existing tag).
5. Downloads the published/draft release assets into platform folders under `artifacts/`.
6. Publishes the final release:
   - **Beta**: `release.yml` seals the signed inventory, activates it to GitHub and OSS, and verifies public readback.
   - **Stable**: `release.yml` uploads verified assets to a draft; `release all` promotes the verified draft to a published, latest, non-prerelease release.

```sh
./build release all                               # release the current version/tag
./build release all 2.0.6-Beta.1 --bump-revision --bump-ios
                                                  # bump version, sync, commit, tag, push, release
./build release all --draft                       # stop at a draft
./build release all --dry-run                     # print the plan
./build release all --no-push                     # skip git pushes
./build release all --download ./artifacts        # custom artifact root
```

The implementation lives in [full-release.mjs](../../scripts/cicd/lib/release/full-release.mjs). The release workflow uses `skip_candidate=true` when a full Beta is dispatched so it rebuilds from the tagged sources instead of reusing older candidate artifacts.

### Manual release building blocks

For repairs or partial runs, the underlying release subcommands remain available:

```sh
./build release prepare <vX.Y.Z-tauri>
./build release publish <tag> --artifacts-dir <dir> --stage-dir <dir> --updater-dir <dir>
./build release manifest --target darwin --arch aarch64 --bundle-dir <dir>
./build release homebrew <tag> [--pr]
./build release mirror --channel all
./build release find-candidate <sha> --tag <tag>
```

## Branch verification and cloud packages

The [CI workflow](../../.github/workflows/ci.yml) computes affected platforms from changed paths, Cargo dependencies and directly included host files. Android and HarmonyOS are isolated from routine CI and packaging (old Android Tauri and HarmonyOS Web CI workflows are retired; see [Future Platforms](future-platforms.md)). Select `desktop` to check macOS, Windows, Linux and shared capsule behavior. `contracts` runs `./build check contracts` (`scripts/contracts/`), `arch` runs `./build check arch`, and shared Core/Linux/iOS jobs run when affected.

```sh
gh workflow run ci.yml --ref "$(git branch --show-current)" -f platform=desktop
./build macos-aarch64 --cloud --wait --download ./artifacts
./build macos-x86_64 --cloud --smoke
./build windows --cloud --smoke
./build linux --cloud --reuse --wait
./build ios --cloud
```

Cloud builds use the current remote branch unless `--ref` is supplied. Linux reuse selects a successful run for the same commit with downloadable packages. A manual branch build produces workflow artifacts and leaves public releases unchanged.

The [native acceptance action](../../.github/actions/smoke-desktop/action.yml) uses the executable built by the job. Linux exercises the installed DEB in private X11 and Wayland sessions, including AT-SPI, disabled-Ask focus rejection, window restoration and capsule focus. Windows checks the rendered confirmation control, monitor work area and onboarding through UI Automation. macOS assembles and verifies an application bundle. For DMG or installer validation, request a [Build](../../.github/workflows/build.yml) with smoke checks.

## Versions

[version.json](../../version.json) is the single centralized version source:

```json
{
  "version": "2.0.5-Beta.2",
  "revision": 244,
  "iosBuildNumber": 30
}
```

- `version`: SemVer plus channel (`X.Y.Z`, `X.Y.Z-Beta.N`, optional `+build.*`).
- `revision`: Linux/Android/Harmony package revision and Windows/Linux package revision suffix.
- `iosBuildNumber`: iOS `CURRENT_PROJECT_VERSION`.

[Version tooling](../../scripts/cicd/lib/version.mjs) derives and verifies every remaining version file: [VERSION](../../VERSION), the desktop Cargo manifests (`openless-all/desktop/{,linux/,ui/}Cargo.toml`) and root `Cargo.lock`, [package-revision](../../openless-all/linux/host/package-revision), the runtime revision mirror (`openless-all/linux/runtime/package-revision`), [Version.xcconfig](../../openless-all/ios/Config/Version.xcconfig), and the Harmony `app.json5` version fields.

```sh
./build version check             # verify every derived copy matches version.json
./build version sync              # propagate version.json -> all derived files
./build version set 2.0.6-Beta.1 --bump-revision --bump-ios
./build version show              # print every resolved version value
```

Edit only `version.json` (or use `version set`), then run `version sync`; do not hand-edit derived version files. `./scripts/bump-version.sh` is a thin wrapper around the same CLI. Existing tags retain the `v<version>-tauri` format for channel and updater compatibility.

## Workflows

| Workflow | Responsibility |
| --- | --- |
| [CI](../../.github/workflows/ci.yml) | Verify versions, select affected `contracts`, `arch`, desktop, and iOS jobs, and enforce the final gate (Android and HarmonyOS isolated). |
| [Build](../../.github/workflows/build.yml) | Build selected desktop or iOS branch packages, warm desktop caches and supply artifacts to release jobs. |
| [Linux packages](../../.github/workflows/linux-packages.yml) | Produce and verify Ubuntu DEB and Fedora RPM payloads and checksums. CI validation packages compile unoptimized while published builds keep the full release profile. |
| [Release](../../.github/workflows/release.yml) | Validate the immutable tag and source ancestry, prepare the draft, verify desktop signatures, assemble release assets, and publish/mirror verified releases. |
| [Distribute](../../.github/workflows/distribute.yml) | Mirror published desktop releases, update the Homebrew cask and maintain caches. |
| [iOS development](../../.github/workflows/ios-dev-ipa.yml) | Run iOS tests and package the unsigned device IPA. |

## Integrity and caching

- The [Rust action](../../.github/actions/setup-rust/action.yml) caches the unified root Cargo workspace and iOS targets. Contract-suite npm dependencies use `scripts/package-lock.json`. Signing credentials remain outside dependency caches.
- Desktop installers keep the existing bundle identifiers, installer metadata, standalone `openless-all/desktop/packaging/` CLI (`@tauri-apps/cli`), and `-tauri` release tag contract. The [native notice generator](../../openless-all/desktop/scripts/notices.mjs) collects licenses from the selected target's locked runtime graph.
- Local macOS bundles may use ad hoc signing. A successful local signature check does not establish Developer ID notarization. Distribution uses the release signing configuration and verifies the app and disk image.
- Windows builds include the x64 and x86 TSF libraries. NSIS carries desktop updates. Eligible stable versions also produce MSI packages. Keep executable provenance and matching symbols with the build.
- iOS sideload builds validate deployment floors, App Group alignment, extension boundaries, SenseVoice SHA-256 and ZIP permissions before packaging the unsigned `.ipa`.
- Release promotion with `reuse_run_id` requires a completed Build for the exact tag commit and rejects paused Android/HarmonyOS package assets. Verify the installer set, updater signatures, target architectures and checksums against that commit before publication.
