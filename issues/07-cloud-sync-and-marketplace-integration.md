# 07: Audited E2EE Cloud Sync Re-Integration & Style-Pack Marketplace Adapter

**Wave:** Wave 2 (Runs in parallel with `02`–`06`, `08`–`09`, and `12`; zero crate overlap)
**Layer:** Adapter Layer (`crates/adapters/sync` + `crates/adapters/marketplace`)

**What to build:**
Following "reuse audited clean foundations, completely rewrite tangled client glue", migrate the audited post-quantum hybrid E2EE sync crates (`sync-protocol` and `sync-client`) into the new architecture, rewrite the client-side sync orchestration cleanly against Ticket 01 abstract ports (exposing a platform-neutral sync command seam shared directly by desktop and Phase 2 mobile), and build the online-protocol-compatible style-pack marketplace adapter.

Core behaviors:
1. **Migrate Audited E2EE Engine & Rewrite Decoupled Sync Adapter**:
   - Port the audited `sync-protocol` (Epsilon+ pure wire protocol) and `sync-client` (`SyncEngine` port engine) per Ticket 01's audit report—never hand-roll or rewrite cryptographic primitives.
   - **Completely discard legacy `core/src/sync` glue**; implement clean orchestration in `adapters/sync` solely via Ticket 01 abstract ports (document snapshots, local ledger, credentials, WebDAV directory).
   - Support selectable scopes (core data, history/activity, opt-in credentials—credentials stay local by default), explicit sync disclosure consent (pausing until accepted), official storage and custom HTTPS WebDAV, device pairing/recovery/revocation, disconnect cleanup (preserving local data), and platform-neutral sync commands reusable by Phase 2 mobile clients.
2. **Marketplace Online-Protocol Adapter**:
   - Implement GitHub OAuth device-flow login, marketplace browse/search, detail view, like, download/install, and upload/manage flows in `adapters/marketplace`, maintaining wire compatibility with the existing online marketplace service.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 contracts, base-reuse audit report, and this ticket's crate stubs; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for `sync-protocol`, `sync-client`, `mobile-sync` command contract, `shared/sync-disclosure.json`, and marketplace/GitHub identity clients (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; unrelated UI or business modules.

**Status:** ready-for-agent

- [ ] Migrated `sync-protocol` and `sync-client` maintain strict acyclic dependencies, zero rewritten crypto primitives, and complete detachment from legacy `core` glue types.
- [ ] Write black-box TDD tests across `adapters/sync`'s narrow interface with in-memory fake WebDAV/ledger/credential ports (red-then-green evidence): vault creation, two-device merge, scope filtering, consent gating, revocation, and disconnect cleanup.
- [ ] Expose a platform-neutral sync command interface directly consumable by Phase 2 iOS/HarmonyOS/Android clients.
- [ ] Verify marketplace adapter flows (GitHub device OAuth, list, detail, like, download, upload) against fake HTTP transport preserving online protocol compatibility.
- [ ] Report new third-party dependencies for root `[workspace.dependencies]` consolidation without introducing duplicate HTTP/TLS stacks.
