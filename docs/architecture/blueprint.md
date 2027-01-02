# Ticket 01 · Shared Rust core

**Decision.** Feature-owned contracts let a native adapter compile while the corresponding
domain rules are changing. A central command/effect dispatcher would put new features in
the same dispatch and state files. The selected split costs seven extra manifests and
keeps each rule implementation out of its consumers' builds.

## Dependency graph at the Gate

The [workspace](../../Cargo.toml) registers 33 packages. Each member manifest declares
its direct edges. The table records the initial topology for review. A comma separates
direct dependencies and braces group packages with identical edges. Each edge points
to a smaller rank, including every target-specific edge.

| Rank | Module and responsibility | Direct dependencies |
|---|---|---|
| 0 | V · domain/values, shared IDs, media and async types | — |
| 0 | SP · adapters/sync/sync-protocol, reserved wire format | — |
| 1 | C · domain/credentials, protected storage | V |
| 1 | D, K, H, L · dictation, knowledge, history, lifecycle contracts | V each |
| 1 | SC · adapters/sync/sync-client, reserved engine | SP |
| 2 | P, R, S · provider, remote and sync contracts | V, C each |
| 2 | A · assist contract, selection and actions | V, D |
| 2 | M · marketplace contract, style exchange | V, C, K |
| 2 | Dictation, knowledge and history rules | V and own contract each |
| 2 | Credentials adapter, adoption and vault mapping | V, C |
| 3 | Provider and remote rules | V and own contract each |
| 3 | Assist rules | V, A, D |
| 3 | Lifecycle rules, including disclosure decisions | V, L, S |
| 3 | F · application/facade, client projections and operations | All 11 domain contracts including V |
| 3 | Storage adapter, migration and local replica | V, C, P, K, H, L, S |
| 3 | Provider adapter, inference and search | V, C, P, A, L |
| 3 | Sync adapter, engine and ledger integration | V, C, S, SC |
| 3 | Marketplace adapter, OAuth and exchange | V, C, K, M |
| 3 | OS adapters {macos, windows, linux}, native capabilities | V, C, D, A, R, L each |
| 4 | Application, use-case coordination | F, 11 domain contracts, seven rule packages |
| 4 | Desktop UI kit, rendering, IME and client binding | F |
| 5 | Desktop views, screens and capsule | F, desktop UI kit |
| 6 | Desktop host, constructor wiring | Application, storage, credentials, providers, sync, marketplace, UI kit, views, one target OS |

The [checker](../../tools/check-architecture.py) derives layers from member directories.
It checks declared edges across dependency kinds and targets, including dormant edges.
A topological ordering exists exactly when there are no cyclic SCCs or self-loops.
The table is a snapshot. New features require no checker registration.

Run `cargo metadata --format-version 1 --all-features --locked --offline | python3 -B tools/check-architecture.py`.
The checker reads member TOML to verify inheritance before Cargo expands it. It uses
Python 3.11's `tomllib` or the TOML reader bundled with pip on older Python installations.

## Integration seams

- [CoreFacade](../../crates/application/facade/src/lib.rs) is the only client interface.
  Read a snapshot, subscribe after its cursor, and resnapshot on a gap. Submit commands
  with request IDs. Cancel by operation ID. The caller alone receives private results.
  Desktop and future iOS, HarmonyOS and Android hosts share these semantics and sync
  commands. The foreign representation belongs to Ticket 14.
- [CorePorts](../../crates/application/src/ports.rs) groups injected capabilities.
  Host wiring resolves directories and identity, supplies secure items to the vault,
  injects credential adoption into migration, and binds the engine to one local ledger.
  UI and native thread dispatch stay behind adapter interfaces.
- [SyncData and SyncJournal](../../crates/domain/sync/src/ports.rs) share one transaction
  authority. The sync adapter supplies the engine merge function. A local edit and outbox
  sequence commit together. Publication progress survives interruption. Restore the
  exact disclosure decision before syncing. Disconnect preserves user records.
- Delivery distinguishes a confirmed edit, a definite failure, focus drift and uncertain
  completion. Only a confirmed edit yields a restoration receipt. Stop native focus tests
  immediately when their isolated target loses focus.

## Exclusive implementation ownership after approval

Paths below are relative to `crates/`. The seven nested `contract/` packages,
standalone contracts and `application/facade` stay frozen. Each writer owns local fakes
and tests. One integrator coordinates root dependency, patch and lockfile updates.

| Ticket | Implementation tree |
|---|---|
| 02 | adapters/{storage,credentials} |
| 03 | domain/providers and adapters/providers |
| 04 | domain/dictation |
| 05 | domain/{knowledge,history} |
| 06 | domain/{assist,remote} |
| 07 | adapters/{sync,marketplace}, including both reserved sync packages |
| 08 | domain/lifecycle |
| 09 | adapters/desktop-ui-kit |
| 12 | adapters/os-{macos,windows,linux} and corresponding platform packaging |

Tickets 10 and 11 take application composition and desktop views respectively.
Ticket 13 assembles the host and shared assets. See the [reuse audit](base-reuse-audit.md).

## Acceptance hooks for later tickets

| Owner | Observable check |
|---|---|
| 02, 13 | Interrupt a synthetic official upgrade, resume, compare settings, channel order, protected keys, SQLite relationships, recordings and usage, then relaunch after a new edit. Block ordinary reads on migration failure. Preserve the source across database and keychain commits. |
| 07, 13 | Exercise saved consent, conditional writes, staged pull recovery, credential opt-in and disconnect. Round-trip marketplace device login and listings against approved protocol fixtures. |
| 12, 13 · macOS | Compare native chrome, traffic lights, safe areas and vibrancy with a standard window. Exercise DirectoryLayout and native preferences under an isolated identity. Inspect signed bundle, icon and SMAppService.mainApp enable/disable in Login Items. Verify no raw executable registration. |
| 12, 13 · Windows | Exercise known folders, credential access, per-monitor DPI transitions, executable icon and startup registration on Windows. |
| 12, 13 · Linux | Exercise XDG overrides and defaults, desktop identity, autostart, IME and nonfocused X11/Wayland overlays on Linux. |

Check native behavior against the applicable official guidance on each target.
The Gate checks declarations only. No product implementation or native acceptance is implied.
