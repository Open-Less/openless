# 05: Style Packs, Auto App Routing, Personal Dictionary, Correction Learning, & History

**Wave:** Wave 2 (Runs in parallel with `02`–`04`, `06`–`09`, and `12`; zero crate overlap)
**Layer:** Domain Layer (`crates/domain/knowledge` + `crates/domain/history`)

**What to build:**
Rebuild the pure-domain personalization and history subsystems as cohesive Deep Modules: style packs with foreground-app/browser auto-routing, personal dictionary & vocabulary presets, automatic vocabulary/correction learning from post-insertion manual edits, dictation history with recording retention & auxiliary re-transcription/re-polishing, and daily activity stats & usage ledger. All storage and model calls inject across Ticket 01 abstract ports.

Core behaviors:
1. **Style Packs & Auto App Routing**:
   - Built-in and custom style-pack CRUD, archive import/export, hotkey switching, and automatic style matching by foreground app or browser scene (supporting per-session auto-style skip).
2. **Personal Dictionary, Presets, & Auto-Correction Learning**:
   - Manage personal dictionary terms, vocabulary presets, and correction rules with rule provenance.
   - Pure cursor-window and minimal-diff edit analysis observing user manual fixes after insertion to propose worthy new dictionary terms and correction rules (accept or dismiss).
3. **History, Recording Retention, & Auxiliary Re-Processing**:
   - History search, batch operations, retention-policy expiration cleanup for saved recordings, and re-transcription / re-polishing via alternative channels through abstract ports.
4. **Daily Activity Stats & Usage Ledger**:
   - Aggregate daily word counts, durations, app usage distribution, and per-provider usage ledger records.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 contracts and this ticket's crate stubs; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for style packs, app style routing, vocabulary/presets, correction/expression observation, host-document minimal-edit algorithms, history/retention/re-transcription, and activity/usage ledger behavior (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; unrelated UI, sync, or OS adapter modules.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests across these domain modules' narrow interfaces with in-memory fake ports, providing red-then-green evidence.
- [ ] Verify style-pack CRUD, archive import/export, foreground-app/browser auto-routing matches, and per-session skip.
- [ ] Verify personal dictionary, presets, minimal-diff edit extraction, and auto-learned suggestion generation, acceptance, and dismissal.
- [ ] Verify history query/deletion, recording retention expiry cleanup, and auxiliary re-transcription/re-polishing flows.
- [ ] Verify accurate daily activity and provider usage ledger aggregation with zero DB, UI, or OS dependencies in domain crates.
