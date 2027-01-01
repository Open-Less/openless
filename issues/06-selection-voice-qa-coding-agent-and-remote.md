# 06: Selection Voice Editing, Ask/QA, Coding Agent Guard, Less Computer, & Remote Input

**Wave:** Wave 2 (Runs in parallel with `02`–`05`, `07`–`09`, and `12`; zero crate overlap)
**Layer:** Domain Layer (`crates/domain/assist` + `crates/domain/remote`)

**What to build:**
Rebuild all advanced voice-interaction domains as pure, platform-agnostic Deep Modules: selection-based voice editing with minimal-diff preview, multi-turn Ask/QA assistant, Coding Agent orchestration with command risk guard and MCP health checks, Less Computer voice actions, and cross-device remote audio input protocol. All external capabilities inject via Ticket 01 abstract ports.

Core behaviors:
1. **Selection Voice Editing**:
   - Capture selected text context, interpret voice intent (automatic or manual rewrite/polish/translate/custom instruction), generate a minimal-diff edit plan and preview state, and safely apply or restore original text while rejecting stale selection drift.
2. **Ask / QA Voice Assistant**:
   - Multi-turn QA session snapshot lifecycle, voice input capture, context/attachment binding, and optional web-search fallback.
3. **Coding Agent Guard & Less Computer**:
   - Encapsulate coding-agent detection, model listing, connectivity checks, permission modes, and run outcomes.
   - Implement command risk assessment guard (`CommandRisk`) to block or gate dangerous commands, plus MCP server health reporting.
   - Implement Less Computer hotkey actions and voice control session state machine.
4. **Cross-Device Remote Input**:
   - Implement constant-time pairing PIN verification (side-channel safe), remote audio frame codec, stream sequence validation (anti-reorder / anti-replay), and session lifecycle.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 contracts and this ticket's crate stubs; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for selection voice / edit plans, QA/Ask & search, Coding Agent & guard, Less Computer, and remote input protocol behavior (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; unrelated UI, sync, or OS adapter modules.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests across these modules' narrow interfaces with in-memory fake ports, providing red-then-green evidence.
- [ ] Verify the full selection-voice loop: capture -> intent -> minimal-diff preview -> safe apply / cancel / stale-selection rejection.
- [ ] Verify Ask/QA multi-turn state transitions, attachment handling, and web-search degradation.
- [ ] Verify Coding Agent runs, high-risk command gating, MCP health status reporting, and Less Computer session actions.
- [ ] Verify constant-time pairing PIN checks, frame codec round-trips, and out-of-order / replay rejection with zero UI, OS, or network-framework dependencies in domain crates.
