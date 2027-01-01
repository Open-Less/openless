# 08: Existing Onboarding State Machine, Permission Gating, Settings Effect Plan, & Updates

**Wave:** Wave 2 (Runs in parallel with `02`–`07`, `09`, and `12`; zero crate overlap)
**Layer:** Domain Layer (`crates/domain/lifecycle`)

**What to build:**
Rebuild the pure-domain application lifecycle controller: cold-start snapshot generation, per-platform permission gating, the existing first-run onboarding state machine (preserving 1:1 existing behavior), deterministic settings effect planning with hotkey conflict resolution, single-instance CLI intent dispatch, and signed desktop update verification. All external permissions, storage, and HTTP checks inject via Ticket 01 abstract ports.

Core behaviors:
1. **Platform Profiles & Startup Permission Gate**:
   - Encapsulate macOS / Windows / Linux platform profiles (shortcut rules, required OS permissions, platform policies).
   - Generate `StartupSnapshot` and gate startup when required permissions are missing, automatically unlocking once real permission state is verified.
2. **Existing First-Run Onboarding State Machine (1:1 Parity)**:
   - Preserve existing onboarding step progression, persistence, exit/resume, and completion markers—do not mix in deferred `#1757`–`#1763` UX redesign work, while keeping the interface clean and deep for future extension.
3. **Settings Effect Planning & Conflict Handling**:
   - Translate preference, hotkey, launch-at-login, and pipeline changes into deterministic `SettingsEffectPlan` and `SettingsEffectReceipt`, cleanly reporting hotkey collisions and partial failures.
4. **CLI Single-Instance Dispatch & Signed Update Verification**:
   - Parse and dispatch `CliIntent` actions for single-instance handoff.
   - Parse stable/beta update release metadata and verify cryptographic signatures against the release public key.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 contracts and this ticket's crate stub; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for startup snapshot, permissions, existing onboarding, platform profiles, settings effect plans, CLI/single-instance, and updates behavior (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues (explicitly forbidden to read `#1757`–`#1763`); unrelated UI or business modules.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests across `domain/lifecycle`'s narrow interface with in-memory fake ports, providing red-then-green evidence.
- [ ] Verify macOS, Windows, and Linux permission-gate evaluation, missing-permission blocking, and recovery progression.
- [ ] Verify existing onboarding state transitions and persistence with 1:1 behavioral parity.
- [ ] Verify settings effect planning, hotkey collision handling, and failure receipts.
- [ ] Verify CLI single-instance dispatch and update signature acceptance/rejection with zero UI, OS, or HTTP dependencies in the domain crate.
