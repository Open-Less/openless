# 10: Application Layer Composition & Cross-Domain Integration TDD

**Wave:** Wave 3 (Runs in parallel with `11`)
**Layer:** Application Layer (`crates/application`)

**What to build:**
Compose all Wave 2 domain modules (`03`–`06`, `08`) and core adapters (`02`, `07`) inside `crates/application` to deliver the complete, single top-level `CoreFacade` for desktop and Phase 2 mobile clients. Wire all cross-domain workflows (e.g., startup legacy migration -> permission gate -> dictation with foreground-app auto-style routing & personal dictionary -> safe delivery/fallback -> history/stats & post-edit correction learning -> E2EE sync) and verify the full end-to-end business core across the single highest seam (Seam 1).

Core behaviors:
1. **Strict DIP Composition**:
   - `crates/application` orchestrates domain Deep Modules and accepts all concrete I/O adapters strictly via Ticket 01 abstract ports—zero hardcoded SQLite, HTTP, UI, or OS dependencies.
2. **Complete Single `CoreFacade`**:
   - Implement versioned command execution, state snapshot queries, event broadcasting, and lagged sequence replay as the sole business brain entrypoint for all platforms.
3. **End-to-End Cross-Domain Use Cases**:
   - Connect official-release migration, startup permissions, providers/pipelines/local ASR, core dictation & style/vocabulary integration, history & re-transcription, selection voice / QA / Coding Agent / Less Computer / remote input, E2EE sync, and marketplace flows.

**Blocked by:**
- 02: Local Storage, OS Credentials, & Lossless Legacy Migration
- 03: Provider Registry, Multi-Channel Failover, & Local ASR Management
- 04: Dictation Engine, Audio DSP, & Text Delivery Policies
- 05: Style Packs, Auto App Routing, Personal Dictionary, Correction Learning, & History
- 06: Selection Voice Editing, Ask/QA, Coding Agent Guard, Less Computer, & Remote Input
- 07: Audited E2EE Cloud Sync Re-Integration & Style-Pack Marketplace Adapter
- 08: Existing Onboarding State Machine, Permission Gating, Settings Effect Plan, & Updates

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, public interfaces delivered by Tickets 01–08 in this branch, and `crates/application` stub.
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; legacy reference source (compose strictly from the new branch's clean public interfaces).

**Status:** ready-for-agent

- [ ] Write cross-domain black-box integration TDD tests at Seam 1 (`CoreFacade` + in-memory fake I/O ports) with red-then-green evidence.
- [ ] Verify end-to-end integrated workflows: legacy migration startup -> permission gate -> dictation with auto-style & dictionary -> delivery/clipboard fallback -> history/stats & correction learning -> selection voice/QA/remote input -> E2EE sync & marketplace.
- [ ] Verify strict unidirectional dependencies: `crates/application` depends only on domain crates and abstract ports (zero UI framework or OS adapter dependencies) with minimal interfaces.
- [ ] Consolidate multi-step assertions cleanly and pass `cargo test --jobs 4` across the composed core.
