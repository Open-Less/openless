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

See [the build guide](building.md) for dependencies, isolated profiles and output paths.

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

### Local build cache

After a successful local `./build local`, `./build test`, `./build check`, or `./build <platform>` run, the CLI measures this cache and automatically removes the least-recently-used entries when the total exceeds 30 GiB; the cache just built is preserved. `--dry-run` and CI runs skip cleanup, and `--no-cache-cleanup` disables it for one command. Set `OPENLESS_LOCAL_CACHE_LIMIT_GB` or pass `--limit-gb <n>` to override the limit.

```sh
./build cache local report            # show current local cache entries and limit
./build cache local prune             # prune down to 30 GiB
./build cache local prune --limit-gb 20
./build cache local prune --dry-run   # show what would be removed
```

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

`artifacts/` is untracked and uses one folder per platform. Use these commands for local builds and cloud downloads.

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

### Manual release building blocks

For repairs or partial runs, the underlying release subcommands remain available:

```sh
./build release prepare <vX.Y.Z-tauri>
./build release publish <tag> --artifacts-dir <dir> --stage-dir <dir> --updater-dir <dir>
./build release manifest --target darwin --arch aarch64 --bundle-dir <dir>
./build release homebrew <tag|latest> [--channel stable|beta] [--pr]
./build release mirror --channel all
./build release find-candidate <sha> --tag <tag>
```

### Homebrew distribution

[Distribute & Maintenance](../../.github/workflows/distribute.yml) reconciles the official tap on publication, release edits, successful Release runs and a six-hour schedule. The last two paths cover publications made with `GITHUB_TOKEN`. Stable follows GitHub's latest release. Beta follows the highest published `vX.Y.Z-Beta.N-tauri` prerelease. Drafts and builds without a public release never become install targets.

Each channel downloads the two macOS DMGs from GitHub Releases, checks the versions and SHA-256 digests, and rechecks the latest tag before writing. The tap stores only the recipe. The installers stay on GitHub Releases. Stable updates `Casks/openless.rb` on `automation/homebrew-cask`. Beta updates `Casks/openless@beta.rb` on `automation/homebrew-cask-beta`. Each channel reuses its open PR against the default branch. Tap users see an update after review and merge.

For manual reconciliation choose `homebrew-cask` and a channel in Distribute & Maintenance. An explicit tag selects its own channel and must still be current. Locally, omit `--pr` to update the working copy only. If Actions cannot open PRs, configure `HOMEBREW_CASK_PR_TOKEN` with repository Contents and Pull requests write access. Otherwise the job posts a comparison link for a maintainer to open the prepared PR.

## Branch verification and cloud packages

### macOS runner selection

Same-repository PRs use the hosted `xcode-27` ARM64 image for desktop checks. Fork PRs and pushes use `macos-latest`. All PRs must pass the Apple Silicon architecture check, the GPUI tests and the desktop smoke test. iOS still requires Xcode 27.

When both suites request Xcode 27, **iOS + macOS Checks** runs them in sequence on one Apple Silicon machine. A manual full run can select the same path with `-f platform=all -f macos_runner=xcode-27`. The standalone macOS job is then redundant. CI Gate checks the individual iOS and desktop step outcomes and fails if either required result is missing, skipped or unsuccessful.

If GitHub cancels a macOS job before assigning a runner, confirm the job has zero steps and a hosted runner acquisition annotation. On a same-repository PR, apply the `ci:macos-15` or `ci:macos-latest` label to start a new PR run on that ARM64 image. Use one label at a time. If both exist, `ci:macos-15` takes precedence. Removing a label takes effect on the next PR run. Re-running an existing job keeps the original event and image selection. Investigate any actual test failure on its original image.

### Manual checks and builds

```sh
gh workflow run ci.yml --ref "$(git branch --show-current)" -f platform=desktop
./build macos-aarch64 --cloud --wait --download ./artifacts
./build macos-x86_64 --cloud --smoke
./build windows --cloud --smoke
./build linux --cloud --reuse --wait
./build ios --cloud
```

Cloud builds use the current remote branch unless `--ref` is supplied. Linux reuse selects a successful run for the same commit with downloadable packages. A manual branch build produces workflow artifacts and leaves public releases unchanged.

## Versions

[version.json](../../version.json) controls the release version and platform build numbers.

```sh
./build version check             # verify every derived copy matches version.json
./build version sync              # propagate version.json -> all derived files
./build version set 2.0.6-Beta.1 --bump-revision --bump-ios
./build version show              # print every resolved version value
```

## Distribution checks

- Local macOS bundles may use ad hoc signing. A successful local signature check does not establish Developer ID notarization. Distribution uses the release signing configuration and verifies the app and disk image.
- Windows builds include the x64 and x86 TSF libraries. NSIS carries desktop updates. Eligible stable versions also produce MSI packages. Keep executable provenance and matching symbols with the build.
- Release promotion with `reuse_run_id` requires a completed Build for the exact tag commit and rejects paused Android/HarmonyOS package assets. Verify the installer set, updater signatures, target architectures and checksums against that commit before publication.
