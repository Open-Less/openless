# Core filesystem boundary

`openless-core::ports::FileSystemPort` is the blocking filesystem boundary.
`fs_ops` only dispatches to this port: it does not choose an OS or implement
native permissions/directory flushing. Core store, model, attachment and E2EE
filesystem calls use that dispatcher. Open handles, metadata and directory-entry
values retain their standard-library types so streaming, seek, file locking and
handle-based validation keep their existing semantics; this is a local-filesystem
port, not an in-memory virtual filesystem API.

## Host composition

The macOS, Windows and generic Tauri entry points, Android initialization,
HarmonyOS initialization and Linux backend factories explicitly install the
adapter in `openless-all/app/hosts/filesystem.rs` before opening stores. The Linux
shared-provider factory also installs it before opening the usage ledger.

The process-wide installation is immutable: legacy store/free-function APIs share
one host filesystem, including background tasks. The first installation wins;
a subsequent native initialization cannot replace an injected adapter under an
in-flight transaction. Production calls without installation fail closed with
`NotConnected`, rather than silently selecting a native implementation in Core.

The shared native adapter preserves:

- exclusive creation and Unix `0600` secret files;
- private Unix `0700` directories;
- same-volume atomic replacement via rename;
- Unix directory `fsync` and the existing non-Unix no-op behavior;
- Windows read/write reopening for `sync_all`;
- hard-link-based no-replace E2EE publication and symlink-aware metadata checks.

The `atomic_write` port operation writes/syncs an exclusive sibling temporary
file and then renames it. Directory flushing is a separate operation: its failure
**after publication** must remain `OutcomeUnknown`, not an ordinary failed write.
Core retains E2EE mutation permits, recovery journals, cleanup/rollback policy,
unchanged-content durability checks, and pre/post-publication fault tests.

## Tests and isolation gates

`test-filesystem` supplies the same local adapter to independent test binaries.
It is enabled only through dev-dependencies (including Core's self dev-dependency),
not by production host dependencies or default features. Explicit installations
still take priority over the fallback. This covers tests which include host
sources using `#[path]` but never execute the application's startup function.

`desktop-platform-isolation-contract.test.mjs` permits no platform selectors
anywhere in Core source, including `fs_ops.rs` and security fixtures. It also
rejects direct native filesystem opens/effects and checks explicit installation
and dev-only test-adapter configuration in every host composition root.
Unix-only symlink fixture mechanics live outside Core, beside the native adapter.

Validation commands (from the repository root unless noted):

```sh
(cd openless-all/app && cargo test -p openless-core --locked)
node openless-all/app/scripts/desktop-platform-isolation-contract.test.mjs
node openless-all/app/scripts/filesystem-native-crosscheck.mjs
git diff --check
```

The native cross-check requires the Linux, Apple Darwin, Windows MSVC, Android
and HarmonyOS Rust standard-library targets. It type-checks the actual adapter
and native test fixtures against the actual port trait without foreign linkers.
It does **not** claim to execute macOS/Windows native integration tests on Linux;
those still run in their native CI jobs.
