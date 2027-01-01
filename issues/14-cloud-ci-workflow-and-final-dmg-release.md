# 14: Brand-New Cloud CI/Workflow, Single-Artifact DMG Acceptance, & Phase 2 Mobile FFI Freeze

**Wave:** Wave 5 (Final Release — starts only after Ticket 13 proves all source code and local TDD solid)
**Layer:** Cloud CI/Workflow (`.github/workflows/`) + Single-Artifact Release + Cross-Platform FFI Contract

**What to build:**
Now that all source code, architecture, and local TDD are verified solid by Ticket 13, author a brand-new, minimal, high-signal GitHub Actions CI/workflow from scratch (zero legacy contract gates), push once after explicit human authorization to run full CI to green, build **one** complete macOS App & DMG artifact and execute centralized end-to-end acceptance on that exact artifact, and freeze the unified Rust FFI/ABI contract for Phase 2 mobile thin shells (iOS Swift floating overlays, HarmonyOS, Android).

Core deliverables:
1. **Brand-New Clean Cloud CI/Workflow**:
   - Author concise, modern `.github/workflows/` covering Rust core TDD, acyclicity & dependency hygiene checks, multi-platform desktop compile verification, and release packaging—zero legacy contract scripts or source-string assertions.
   - Verify a completely fresh clone/checkout builds cleanly with zero reliance on untracked host files.
2. **One-Shot Push & Full CI Green**:
   - **After explicit user authorization**, push to trigger the full cloud CI; aggregate any failures and fix systematically until CI is 100% green, citing the exact commit SHA and real CI run evidence.
3. **Single-Artifact Centralized Acceptance & Final DMG Delivery**:
   - Build **one** complete macOS App & DMG using the clean packaging chain and record its `shasum -a 256` digest.
   - Using an isolated user directory and synthetic config, verify all core features on **that same SHA-256 artifact**: official-release upgrade compatibility, all 3 pipelines & streaming/terminal insertion, auto-style routing, dictionary & auto-correction learning, history playback, selection voice, QA/Coding Agent, E2EE cloud sync, marketplace, 1:1 views & floating capsule, plus macOS official compliance (System Settings -> Login Items shows proper `OpenLess.app` with icon and zero black `exec` / magnifying glass; HIG traffic lights; official `~/Library/*` directories).
   - If any defects surface, batch all fixes, rebuild once, re-verify, and deliver the final DMG.
4. **Freeze Phase 2 Mobile FFI/ABI Contract**:
   - Document and freeze the unified Rust core command, snapshot, event stream, and platform-neutral sync contract for Phase 2 iOS (Swift), HarmonyOS, and Android thin shells—guaranteeing zero duplicated mobile business logic.

**Blocked by:** 13: Desktop Composition Root Assembly, Static Assets, Compatibility Audit, & Local QA

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, and all completed source code and local packaging scripts in this `main` branch.
- **Strictly forbidden**: External directories; GitHub cloud legacy README, historical issues, or legacy `.github/workflows/` history (never bring legacy contract gates into the new CI).

**Status:** ready-for-agent

- [ ] Brand-new `.github/workflows/` is clean, minimal, free of legacy contract gates, and proven buildable from a fresh clean checkout.
- [ ] After explicit user authorization to push, full cloud CI passes 100% green with exact commit SHA, CI run status, and log evidence.
- [ ] One single macOS App & DMG artifact is built and every macOS acceptance scenario is recorded against the **same SHA-256 digest** with real evidence (including macOS Login Items showing `OpenLess.app` with proper icon and no raw `exec` / magnifying glass).
- [ ] Final report strictly distinguishes compiled / automated-tested / macOS-real-device-verified / Windows-and-Linux-pending-native-host with zero fabricated pass claims.
- [ ] Phase 2 cross-platform FFI/ABI contract for iOS, HarmonyOS, and Android thin shells is frozen and delivered.
