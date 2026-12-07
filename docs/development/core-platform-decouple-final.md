# PR 1: finish Core platform-policy injection

Base: `origin/beta` at `6a3df7ce`.
Branch: `refactor/core-platform-decouple-final`.

## PR summary

Remove Core's compile-target-based platform bridge. Configuration repositories,
shortcut operations, settings effects, activity buckets, dictation capture and
local-ASR storage now receive the Host's profile or explicit policy. Keep existing
preferences files, aliases, migrations and cloud-sync wire schemas intact.

### Core changes

- Delete `PlatformProfile::current_host_transitional()` and all callers. Core source
  and integration tests contain no `target_os`, `target_env` or `target_arch` checks.
- `PreferencesStore::{open,in_memory,fallback}`, `BackendRepositories::open`, activity
  constructors, shortcut convenience APIs, preference patching and salvage decoding
  require a profile. Existing `*_with_profile` / `*_with_rules` entry points remain.
- Configuration file locations are caller-selected. The preferences repository keeps
  its injected profile across reads, fallback, salvage, writes and sync projections;
  generic repository filenames remain unchanged.
- Retain context-free DTO `Default` / Serde support with a documented `portable()`
  profile, never compiler-target detection. It advertises no native capabilities.
  Hosts must use profile-aware defaults and configuration decoding. Add explicit
  constructors for initial hotkey bindings and status; initialize native Hosts with
  their own profiles rather than these context-free defaults.
- Remove implicit `From<&UserPreferences>` for `HotkeyRuntimeTarget`; settings effect
  planning and dictation capture use explicit profiles.
- Obtain local-ASR storage namespace from the preferences repository's injected
  profile, including the macOS development namespace.
- Move macOS retired-provider lists out of Core into Host policy. Core retains only
  generic retirement/projection APIs accepting a list. Replace the macOS-specific
  model-retirement wrapper with `retire_generic_local_models`; the Host chooses
  whether and where to run it. Windows owns its unsupported-legacy-provider policy.
- Delegate history attachment directory permissions to the existing private-directory
  primitive in `fs_ops.rs`. Unix-only security fixtures remain tests, not policy.

### Host changes

- macOS / Windows: inject profiles in shortcut parsing, validation, restore, capability
  reporting and initial hotkey state; update native configuration and test defaults.
- Linux Host / web: explicitly supply Linux policy for labels, validation, capabilities,
  restore checks and runtime-target projections. Existing profile-aware repository
  opening and backend construction remain intact.
- Android / Harmony: centralize profile selection in the Host; construct backend
  configuration with `BackendConfig::for_profile`. Android owns architecture checks;
  Harmony explicitly selects its own policies, never Linux defaults from the builder.
- Tauri shared: migrate profile-dependent test projections / repository construction.
- Legacy `app/src-tauri` Android-compatible shell: update its consumers too, including
  capability selection, validation, defaults and retired-engine policy adapters.

### Compatibility and gates

No preference keys, filenames, cloud schema versions, credential wire formats or
lockfiles change. Rust callers of formerly context-free platform APIs must now
provide a profile. Existing platform-aware decoding retains historical Windows,
macOS, Linux and mobile defaults rather than applying `portable()` to user files.

The isolation contract no longer exempts the bridge or target-gated shared-type
tests. It rejects OS/architecture/environment detection in Core, checks integration
tests as well, and prevents the retired macOS wrappers from returning. Low-level
filesystem primitives and Unix-only test fixtures have narrowly scoped exceptions.

New / expanded regression coverage includes all-platform repository defaults and
round trips, custom preference paths, activity bucket isolation, data-only defaults,
Windows migrations on every build machine, and skip-auto-style behavior across five
Host profiles. Existing preference-extension and cloud-sync suites also pass.

## Validation

Commands run from the isolated worktree (no source changes to other worktrees):

| Command | Result |
| --- | --- |
| `cargo test -p openless-core --locked` in `openless-all/app` | 2138 passed, 12 ignored, 0 failed |
| `cargo test --workspace --locked` in `openless-all/app` | 2439 passed, 21 ignored, 0 failed |
| `cargo check --workspace --tests --locked` in `openless-all/app` | passed |
| `cargo test --manifest-path openless-all/android/rust/Cargo.toml --locked` | 138 passed, 0 failed |
| `cargo test --manifest-path openless-all/app/crates/openless-tauri-shared/Cargo.toml --locked` | 188 passed, 0 failed |
| `node openless-all/app/scripts/desktop-platform-isolation-contract.test.mjs` | passed |
| `git diff --check` | passed |
| Parse changed Rust sources with `rustfmt --emit stdout` | passed |

### Native validation still required

Do **not** count the following attempted checks as successful native builds:

- macOS `cargo check --target aarch64-apple-darwin --tests --locked`: initial registry
  request failed; offline retry reached native compilation, where this Linux builder's
  `cc` rejected `-arch` / `-mmacosx-version-min=11.0` for Objective-C support.
- Windows `cargo check --target x86_64-pc-windows-msvc --tests --locked`: missing MSVC
  `lib.exe` while compiling native dependencies.
- Legacy Tauri Android shell `cargo check --target aarch64-linux-android --locked
  --offline`: missing `aarch64-linux-android-clang` (NDK toolchain). The standalone
  Android Host's Linux-side contract tests above passed; these are not an APK build.

Run these checks on appropriately provisioned native / cross-build workers during
independent review before merging. This branch is local only: no push or PR creation.
