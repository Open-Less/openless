# CI and releases

Run commands at the repository root. See the [English](building.md) or [Chinese](building.zh.md) build guide for local setup and package formats. The [CLI](../../scripts/cicd/cli.mjs) and the workflows share the same platform checks.

## Checks

Run `./build impact --base WORKTREE --jobs` to see which areas your edits affect. The [planner](../../scripts/cicd/lib/impact.mjs) reads Cargo's dependency graph and maps non-Rust inputs to the jobs that use them. A missing base revision requires the full plan. For a PR, check **Plan & Version Gate** first, then the first failing job in [CI](../../.github/workflows/ci.yml).

| Local command | What it checks |
| --- | --- |
| `./build version check` | Derived versions against [version.json](../../version.json). |
| `./build check contracts` | [Repository and platform contracts](../../scripts/contracts/). Installs the locked Node dependencies when needed. The [runner](../../scripts/cicd/lib/contracts.mjs) also runs the speech worker protocol and Harmony packaging tests on Linux and macOS with Python 3 and OpenSSL. |
| `./build check arch --structural-only` | The [resolved dependency graph](../../scripts/cicd/lib/dependencies.mjs), [Rust syntax checks](../../crates/build-support/tests/architecture/main.rs), repository layout and imported sources. The first run needs the locked crates for all targets. |
| `./build check arch` | The structural checks, [cargo-deny policy](../../deny.toml) and strict Clippy on packages for the current host. Install cargo-deny first. |
| `./build check core` | Shared business rules, file imports, Ask attachments, mobile Rust hosts and two measured dictation fixtures. |
| `bash scripts/cicd/lib/acceptance/portable-storage.sh` | Sync client, two local devices and interop vectors. Requires Node 26. Also runs server tests when the pinned server is checked out. |
| `./build check capsule` | Standalone recording overlay, the picker and the desktop renderer. |
| `node scripts/filesystem-native-crosscheck.mjs` | Storage adapter tests, Core contracts and the Rust targets listed in [the script](../../scripts/filesystem-native-crosscheck.mjs). Use `--host-only` for the first two checks. |

The plan supplies the same job list to the individual jobs and **CI Gate**. A missing, cancelled, skipped or failed required job blocks the gate. The gate runs even if planning fails. Select **CI Gate** as a required status in branch rules.

For the full loopback check, run `git submodule update --init --depth 1 -- services/cloud-sync`, then `bash scripts/cicd/lib/acceptance/portable-storage.sh --with-server`. CI uses this path. It requires the pinned service revision, stages a release in a temporary directory and exercises login renewal, lost acknowledgements, conflict resolution, restart and revocation. Only the identity broker is simulated.

For a manual workflow run, select **CI**, **Run workflow**, then the branch and area. The default `auto` uses the available change set. `all` selects every active area. `desktop` targets macOS, Windows, Linux and the recording overlay.

For desktop event checks, follow the [isolated verification recipes](../../.agents/skills/verify-openless/SKILL.md). The Linux job runs all nine GPUI journeys under Xvfb with Noto CJK fonts. An unavailable window fails the run. Keep evidence of native device access separate.

Linux Host Contracts runs the [GTK editor](../../platforms/linux/scripts/test-real-gtk-field.sh) and [audio inventory](../../platforms/linux/scripts/test-input-inventory.sh) probes on private servers. The X11-only dispatch keeps the X11 checks. Use the package list and command in [CI](../../.github/workflows/ci.yml) on a Linux host. The private wallet test starts a temporary D-Bus session and clears its environment before using the temporary keyring.

### Apple runners

The iOS app and keyboard require Xcode 27. Inspect the runner label and the job steps before diagnosing a failure. A hosted runner acquisition error with zero steps means the suite never started. Rerunning a job reuses its event and image. A desktop runner choice cannot move iOS to an image without the required SDK.

Desktop checks default to `macos-latest`. A same-repository pull request can select `ci:macos-15`, `ci:macos-latest` or `ci:xcode-27`, in that order of precedence. The last option shares the iOS host when both suites apply. Forks retain the standalone desktop checks. Their iOS SDK suite requires a trusted run. Android and HarmonyOS Rust host tests run without enabling package distribution.

A combined Apple job must report separate successful results for iOS and macOS. A standalone macOS job must report its own desktop result. Keep the [macOS check](../../.github/actions/check-macos-desktop/action.yml) on Apple Silicon for pull requests. Use the job logs to diagnose failures that occur after the runner starts.

The [iOS host check](../../scripts/cicd/lib/platforms/ios.mjs) verifies the SDK, SwiftPM packages, Rust host, Rime, audio and speech. Host and device caches use independent keys. A pull request can restore iOS native dependencies. A validated build can save the device Core and licenses together.

### Local cache

`./build cache local report` lists rebuildable caches. Inspect proposed deletions with `./build cache local prune --dry-run`. Remove `--dry-run` to apply the plan.

The [local policy](../../scripts/cicd/lib/cache/local.mjs) defaults to 30 GiB. Eligible local builds preserve the active output and remove older entries above budget. Override the budget with `--limit-gb` or `OPENLESS_LOCAL_CACHE_LIMIT_GB`. Use `--no-cache-cleanup` for one command. GitHub's cache has a separate budget and a separate `./build cache report` command.

## Artifact folders

Local packages and downloaded workflow artifacts go under `artifacts/`, grouped by platform. In CI, the CLI leaves packages in the workflow's upload directories unless `OPENLESS_STAGE_ARTIFACTS=1`.

These commands dispatch GitHub Actions. They require a remote branch and an authenticated GitHub CLI. Use `--ref` to select a different remote revision.

| Command | Result |
| --- | --- |
| `./build all` or `./build artifacts` | Build all active packages in fast mode, wait and download into `artifacts/`. |
| `./build artifacts macos` | Download the macOS packages only. |
| `./build all --mode release --download ./out` | Use the release profile and a different output root. |
| `./build linux --cloud --reuse --wait` | Reuse a successful build for the same revision when its artifacts are still available. |

Use `--no-download` or `--no-wait` with `./build all` to omit those steps. Android and HarmonyOS distribution remain paused. See [mobile build requirements](future-platforms.md).

## Versions

Use `./build version show` to inspect the version, Linux package revision and iOS build number. Edit [version.json](../../version.json) and run `./build version sync`, or run `./build version set <version> --bump-revision --bump-ios`. Verify the derived files with `./build version check`. Review the resulting diff before committing.

## Full release

**Publication changes remote state.** Start with a clean worktree and the intended commit. Review the [release workflow](../../.github/workflows/release.yml), the tag and the signing configuration. `./build release all --dry-run` previews the full command. Do not assume that other subcommands accept this flag.

1. Run `./build release all` for the current version. Supplying a new version or bump flags also writes and commits derived version files.
2. The CLI creates or verifies `v<version>-tauri` at HEAD. It pushes the branch and tag unless you pass `--no-push`. Existing tags cannot move. Disabling the push does not disable workflow dispatch.
3. The CLI locates the tag workflow or dispatches Release. A candidate must match the exact source commit. Check [candidate selection](../../scripts/cicd/lib/release/candidate.mjs) before reusing artifacts.
4. Verify installer signatures, target architectures, checksums, updater metadata, Windows provenance and matching symbols. A local ad hoc signature does not establish macOS notarization.
5. Beta publication verifies the signed inventory on GitHub and OSS. Stable publication promotes a verified draft to the latest release. `--draft` suppresses CLI promotion. Check `OPENLESS_AUTO_PUBLISH_BETA` before pushing a Beta tag, as the push can trigger publication independently.

The final [Build gate](../../scripts/cicd/lib/release/acceptance.mjs) checks the plan, required build and installation jobs, and uploaded packages before recording a reusable candidate. The receipt covers the tag, commit, run attempt, artifact IDs and digests. Unsigned Beta drafts and partial builds cannot create one. A missing or changed inventory forces a fresh build during automatic selection. Explicit reuse fails before draft preparation. The [release verifier](../../scripts/cicd/lib/release/github-release.mjs) checks package names and updater signatures. For each accepted Linux package, the versioned file and its direct download must match the digest in `SHA256SUMS-linux`.

For repairs, use the individual `prepare`, `publish`, `manifest`, `find-candidate`, `mirror` and `homebrew` operations in [the release dispatcher](../../scripts/cicd/cli.mjs). A build run alone does not publish a release.

### Homebrew

[Distribute & Maintenance](../../.github/workflows/distribute.yml) follows published releases, successful Release runs and a schedule. It checks both macOS architectures and the SHA-256 digests before updating a recipe. Stable follows the latest release. Beta follows the highest published Beta tag. Drafts are excluded.

For a manual repair, select `homebrew-cask` and the channel. An explicit tag must still be current. Locally, `./build release homebrew latest --channel stable` updates the working copy. Adding `--pr` can push changes and open a PR. When repository settings restrict PR creation, the workflow can use `HOMEBREW_CASK_PR_TOKEN` or print a comparison link. Tap users receive the recipe after merge. See [installation and update reminders](../guides/homebrew.md).
