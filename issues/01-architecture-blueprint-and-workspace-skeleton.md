# 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Wave:** Wave 1 (Architecture Gate — must stop for human review and approval before unlocking Wave 2)
**Layer:** Global contracts & root workspace (`Cargo.toml` + abstract port/facade contracts + empty crate stubs)

**What to build:**
Design and land the top-level three-layer DIP architecture (`crates/domain/*`, `crates/application`, `crates/adapters/*`, `apps/desktop`), define all minimal Deep-Module abstract port interfaces and the single `CoreFacade` contract, complete the audited base-reuse report, and establish the minimal root `Cargo.toml` with empty member crate stubs so all 9 Wave 2 tickets can execute in parallel with zero file overlap. Stop immediately after delivering the blueprint, audit, and minimal skeleton—do not implement business logic in this ticket.

Core deliverables:
1. **Three-Layer Directory & Crate Dependency Topology**:
   - Define every workspace crate, its single responsibility, its layer (`domain`, `application`, `adapters`, `apps`), and exact allowed dependency edges.
   - Guarantee compile-time acyclicity (`SCC = 0`), strict per-platform directory ownership, and shared `CoreFacade` reuse across desktop and Phase 2 mobile clients (iOS, HarmonyOS, Android).
2. **Deep-Module Abstract Contracts (Ports + Single `CoreFacade`)**:
   - Following Deep Modules (small interface, deep functionality) and DIP, define shared domain value types, minimal outgoing Port Traits (storage, credentials, provider transport, local ASR runtime, audio, text delivery & host document, OS permissions, window/tray control, clock, sync, marketplace), and the single versioned `CoreFacade` (commands, snapshots, event stream).
   - Verify each interface passes the deletion test and leaks zero UI, DB, HTTP, or OS concrete types.
3. **Audited Base-Reuse Report**:
   - Audit `sync-protocol` / `sync-client` from `refactor/l0-clean-slate` and `vendor/` patches + `[patch.crates-io]` from commit `8bc4fc47`.
   - Classify clearly: what to migrate directly (e.g., audited E2EE crates, essential GPUI/CPAL patches), what to rewrite from scratch (e.g., legacy client sync glue formerly inside `core`), what to reject (e.g., `auto-launch`), and which static assets wait until assembly (Ticket 13).
4. **Minimal Root Workspace Skeleton**:
   - Create root `Cargo.toml` with single-source `[workspace.dependencies]` containing only minimal contract-level dependencies (no premature heavy UI/audio/HTTP crates).
   - Pre-create empty crate stubs for Tickets `02`–`13` with member manifests using `{ workspace = true }` only.

**Blocked by:** None (can start immediately)

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, `issues/README.md` (index/DAG table only, to align Wave 2 crate names); read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` for top-level module layout and `sync-protocol`/`sync-client` public interfaces; read-only `git ls-tree` / `git show 8bc4fc47:<path>` (`refactor/l0-clean-slate~1`) for `vendor/` patch notes and root `Cargo.toml` `[patch.crates-io]`. **Never run `git checkout` away from `main`.**
- **Targeted fallback**: If an expected filename differs slightly, targeted keyword lookup via `git ls-tree` inside `refactor/l0-clean-slate` and `8bc4fc47` is allowed (e.g., `vendor`, `OPENLESS`, `sync-protocol`, `sync-client`), without browsing unrelated implementation files.
- **Strictly forbidden**: `issues/02-*.md` through `issues/14-*.md`; any path outside this repository; GitHub cloud legacy README, issues, PRs, or CI files; copying legacy code structure into `main`.

**Status:** ready-for-agent

- [ ] Produce a clear three-layer crate dependency topology matrix proving compile-time acyclicity (`SCC = 0`), per-platform ownership, and zero-overlap Wave 2 nine-way parallelism.
- [ ] Define minimal Deep-Module abstract Port Traits and the single `CoreFacade` contract leaking zero UI/DB/HTTP/OS concrete types and directly reusable by Phase 2 mobile shells.
- [ ] Deliver an evidence-backed base-reuse audit table based on local Git refs `refactor/l0-clean-slate` and `8bc4fc47`.
- [ ] Land the minimal root `Cargo.toml` (`[workspace.dependencies]` only, zero member versions) and empty workspace crate stubs; verify `cargo metadata --no-deps` and `cargo check --jobs 4` succeed.
- [ ] Stop immediately after delivery and await explicit human approval before unlocking Wave 2.
