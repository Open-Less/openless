# PR #1540 blind-review follow-up

This follow-up addresses the three P1 and three P2 findings against
`6337688b85e4e972a4f2eb24872888d6b4a097d0`, plus the reported trailing whitespace.

## Admission and credential invariants

- login1 `Lock` is a conservative admission fence. `Unlock` is only a request
  to re-read properties; it is not evidence that the screen is unlocked.
  Reconciliation publishes authoritative snapshots even when properties equal
  their previous read, correcting state changed by a conservative signal.
  Desktop startup is also pending/blocked until a verified Rebound. Initial
  timeout, session lookup, property and UID failures emit Lost, never Unavailable.
  Only headless startup with confirmed absence of both owner and activation may
  degrade; observer startup failure and owner loss never grant admission.
- `credential-backend` durably binds a configuration directory to `keyring` or
  `systemd-creds` before any secret operation. An advisory directory-local lock,
  atomic replacement, file sync and directory sync serialize initial selection
  across independent instances. Removing the last secret does not remove this
  identity. Read/delete/provider/E2EE/SIWC paths share the binding.
- A bound store never probes or falls back to another backend. An unavailable
  backend returns an error, including on deletion and wrapping-key reads; it
  must not masquerade as an empty alternative store. A Session Bus connection
  failure is distinct from service absence. `NameHasNoOwner` alone is not
  absence: `ListActivatableNames` and a repeated owner query must also exclude
  Secret Service. Before a new machine binding, a pipe-only host-key encryption/
  decryption preflight must succeed, followed by another availability check to
  catch a wallet starting during the preflight. An installed but unusable tool
  does not leave a permanent binding.
- On upgrade from an unbound configuration, existing machine ciphertext retains
  the machine backend. Legacy provider metadata, SIWC transaction state or local
  encrypted E2EE documents without machine ciphertext retain Keyring. This is
  not a merger of already split legacy vaults: changing backends requires an
  explicit credential migration. Do not delete the binding to work around a
  temporarily unavailable service.
- oo7 mutates cached items before persistence. A failed mutation now invalidates
  the epoch and evicts the cached keyring while still inside the serial commit
  barrier. Old snapshots cannot write; explicit unlock reloads disk state. The
  error path does not reacquire the barrier or automatically replay the write.

## Desktop behavior

- Flatpak unlock receives the async request's cancellation flag both while
  waiting for the Portal and at final publication. Cancellation and publication
  are serialized by a short mutex containing no Portal IO. A dropped waiter
  cannot allow a subsequently completed Portal request to publish the vault.
- Qt Ask native close events (including Alt-F4 and window-manager close) are
  ignored locally and post `ask_window_hide` to the authenticated backend.
  Backend revoke/clear precedes the `ask:hide` event that hides the surface.
  Backend/network failure leaves the window visible rather than pretending
  sensitive transient state was discarded.
- Without the Qt native capability, QA hotkeys retain the existing legacy QA
  recording route; GTK is not sent to an Ask window it does not implement.

## Regression coverage and verification

Regression tests cover persistent and concurrent backend selection, service
appearance after a machine-store restart, unavailable bound backends, deletion
without losing the identity, E2EE wrapping-key retention, legacy E2EE binding,
private-bus service absence versus connection failure, idle activatable wallets,
a wallet starting during successful machine preflight, failed preflight followed
by a delayed wallet startup, desktop initial timeout/session/property/UID failures
remaining fenced until valid Rebound, headless-only proven-absence degradation,
a still-locked login1 Unlock request, failed oo7 delete/replace followed by an unrelated successful
write and disk reopen, dropped async unlock with late success, and native-close
cleanup of unsaved/reference sessions. The systemd helper used in unit tests is
only a protocol fixture, not a replacement encryption implementation.

Commands:

```sh
cargo test --offline --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-runtime -p openless-core
cargo clippy --offline --manifest-path openless-all/app/Cargo.toml \
  -p openless-linux-host -p openless-linux-runtime -p openless-core \
  --all-targets -- -D warnings
PATH=/usr/lib/llvm-21/bin:$PATH cargo xwin check --offline \
  --manifest-path openless-all/app/src-tauri/Cargo.toml \
  --target x86_64-pc-windows-msvc --all-targets
git diff --check
```

Results: the Linux host/web/core full test command and strict all-targets
Clippy passed. The Windows MSVC product all-targets cross-check passed with
existing product/vendor warnings (it is not a warning-free Clippy run).
`git diff --check` passed, including the full change against `origin/beta`.
Qt C++ `-fsyntax-only -Wall -Wextra -Werror` passed using the staged Qt headers,
without the optional layer-shell branch.

The Windows command checks the Windows product and its dependencies, not the
Linux-host workspace on Windows. Automated protocol/fault-injection tests do
not replace physical lock-screen, real Flatpak Portal, GTK/Qt hotkey and window-
manager acceptance on a desktop. Qt C++ syntax checking uses the locally staged
Qt 6 headers; a full Qt link requires the complete Qt development/tool package.
