# Core Filesystem & Platform Isolation Boundary

`openless-core` performs zero direct OS filesystem calls and contains no compile-time platform selectors (`target_os`, `target_env`, `target_arch`, `cfg(unix)`, `cfg(windows)`).

- **Abstract contract**: [`openless-core/src/filesystem.rs`](../../openless-all/app/crates/openless-core/src/filesystem.rs) and [`ports.rs`](../../openless-all/app/crates/openless-core/src/ports.rs) (`FileSystemPort`, opaque `File`, `Metadata`, `ReadDir`, `OpenOptions`).
- **Host implementation**: [`openless-all/app/hosts/filesystem.rs`](../../openless-all/app/hosts/filesystem.rs) (installed once per process via `filesystem::install()` before opening stores; uninstalled production calls fail closed with `io::ErrorKind::NotConnected`).
- **Dev-only fallback**: `openless-core`'s `test-filesystem` feature is restricted strictly to `[dev-dependencies]`.

## Automated Enforcement (CI)

All boundary rules are enforced by executable tests rather than prose:

- **Core source & test isolation**: `(cd openless-all/app && cargo test --locked -p openless-core --test platform_boundary_source_contract)`
- **Virtual & native port behavior**: `(cd openless-all/app && cargo test --locked -p openless-core --test filesystem_virtual_contract --test filesystem_port_contract)`
- **Host installation & dev-only `test-filesystem` across all `Cargo.toml`**: `node openless-all/app/scripts/repo-docs-and-boundaries-contract.test.mjs`
- **Production fail-closed `NotConnected` binary & cross-target check**: `node openless-all/app/scripts/filesystem-native-crosscheck.mjs --host-only` (CI) or without `--host-only` (5-target check; type-checking alone does not substitute for native OS integration tests).
