# OpenLess Ground-Up Architectural Rebuild Specification

> **Tracker Policy**: This document serves as the **single master GitHub Issue** in the cloud repository (preventing issue clutter from distracting agents). All 14 executable sub-tasks live locally as standalone files under `issues/01-*.md` through `issues/14-*.md` on the clean `main` branch.

---

## Problem Statement

The legacy OpenLess codebase accumulated severe structural debt across desktop and mobile platforms:

1. **Tangled monolithic core**: Hundreds of modules inside a single core crate formed dense circular dependencies, mixing business logic, UI state, host adapters, and third-party library internals.
2. **Duplicated multi-platform business logic**: Desktop, iOS, Android, HarmonyOS, and client-side cloud-sync glue duplicated state machines and business rules instead of sharing a single source of truth.
3. **Degraded desktop frontend internals**: While the existing desktop visual and interaction experience is strong, frontend internals lacked clean component encapsulation and API separation, leaking business logic and third-party widget types into view code.
4. **Polluted rules, brittle tests, and scattered dependencies**: Legacy contract tests pinned file paths and source strings, dependencies were declared inconsistently across dozens of manifests, and non-standard OS shortcuts (such as writing raw-binary `~/Library/LaunchAgents` plists via `auto-launch`) caused real OS-level regressions (e.g., broken black `exec` icon and magnifying glass in macOS Login Items).

We need a **clean-slate ground-up TDD rebuild** starting from a 0-lines-of-legacy-code orphan `main` branch—preserving **100% of product features**, maintaining **1:1 desktop visual and interaction parity**, ensuring **lossless automatic migration from official releases**, adhering strictly to **official OS standards/HIG**, and unifying all platforms on a **single Rust business core**.

---

## Solution

Execute a **physically isolated, three-layer DIP, Deep-Module, massively parallel TDD rebuild**:

1. **Complete physical isolation**: All new code is written from scratch on the orphan `main` branch (starting only with `AGENTS.md`, `SPEC.md`, `.gitignore`, and `issues/`). The cleaned legacy pure-source branch `refactor/l0-clean-slate` and its parent `8bc4fc47` exist strictly as **local read-only Git references**—never copied structurally. Static assets (icons, locales, prompts) are migrated cleanly on demand once source architecture is solid.
2. **Strict three-layer architecture with Dependency Inversion (DIP)**:
   - **Domain (`crates/domain/*`)**: Pure business models, state machines, rules, and abstract Ports/Seams. Zero UI, DB, HTTP, or OS dependencies.
   - **Application (`crates/application`)**: Composes domain modules and abstract ports; exposes the single minimal `CoreFacade` for desktop and Phase 2 mobile clients.
   - **Adapters (`crates/adapters/*`)**: Concrete implementations (storage & migration, credentials, cloud providers & local ASR, audited E2EE sync & marketplace, unified desktop UI kit, 1:1 desktop views, and per-OS thin system adapters). All platform-specific code and assets stay strictly in their platform directory.
3. **Deep Modules**: Simple, narrow interfaces hiding deep internal implementations; eliminate shallow pass-through wrappers via the deletion test.
4. **Interface-first massive parallelism**: Ticket 01 freezes all abstract port interfaces, `CoreFacade`, and pre-registered empty crate stubs across the workspace. Once approved, **9 independent tickets in Wave 2 (`02`–`09` + `12`)** run in parallel with zero code conflicts, testing against in-memory fakes.
5. **Code & TDD green first, brand-new cloud CI second**: First assemble the desktop app, complete official-release compatibility and OS standard verification, and pass all local TDD suites (Ticket 13). Only after the code is verified solid, author a brand-new minimal GitHub Actions CI/workflow, run it once to full green, verify all features on one single macOS DMG artifact, and freeze the Phase 2 mobile FFI/ABI contract (Ticket 14).

---

## User Stories

### 1. Isolation, Three-Layer Architecture, & Deep Modules
1. As a project owner, I want the rewrite to start from a 0-legacy-code `main` branch containing only `AGENTS.md`, `SPEC.md`, `.gitignore`, and local `issues/`, with legacy source kept read-only in local Git refs, so that AI agents never copy legacy coupling.
2. As a project owner, I want strict Domain / Application / Adapter layering enforcing Dependency Inversion and compiler-verified acyclicity (`SCC = 0`), so that the codebase is easy to maintain, easy to locate, cheap to read, and non-entangled.
3. As a project owner, I want every module designed as a Deep Module (small interface, deep functionality) with minimal cross-module contracts, so that callers and tests carry minimal cognitive load.
4. As a project owner, I want interface-first workspace stubs so Wave 2 domain and adapter tickets execute in massive parallel across isolated crates without merge conflicts.
5. As a project owner, I want all third-party dependencies and internal crate paths declared once in root `[workspace.dependencies]` and introduced lazily from inside out, so that the entire dependency graph is minimal and transparent.
6. As a project owner, I want all platforms (desktop, iOS, HarmonyOS, Android) to share one single Rust business core so that business behavior never diverges across platforms.

### 2. Local Storage, Credentials, & Official-Release Migration
7. As an existing OpenLess user, I want upgrading from an official release to automatically migrate my preferences, provider channels, OS keychain API keys, dictation history, personal dictionary, correction rules, and style packs, so that I lose zero data or configuration.
8. As an existing OpenLess user, I want the new storage layer to use a clean schema while ensuring migration is idempotent and failure-safe, so that repeated launches never duplicate entries or corrupt legacy data.
9. As a desktop user, I want all provider API keys and sync credentials stored in the OS secure keychain rather than plaintext config files, so that secrets remain protected.

### 3. Providers, Multi-Channel Failover, & Local ASR
10. As a user, I want to configure Traditional (ASR + LLM), Multimodal (Omni), or DeepSeek Unified Suite (including TTS) pipelines, so that I can balance latency, quality, and cost.
11. As a user, I want multiple channels per role with enable/disable toggles, priority ordering, and local backup ASR failover, so that dictation remains available when a primary provider fails or is offline.
12. As a user, I want to test provider connectivity with clear structured error categories (auth failure, insufficient balance/quota, unactivated service, rate limit, timeout) and fetch available models, so that troubleshooting is effortless.
13. As a privacy-conscious or offline user, I want to browse, mirror-download, verify safely (no path traversal), relocate storage for, and run local ASR models (e.g., Sherpa-ONNX) with managed runtime leases, so that speech recognition works locally.

### 4. Core Dictation, Audio DSP, & Text Delivery
14. As a desktop user, I want customizable global hotkeys (hold-to-talk, toggle, double-tap, left/right modifier distinction, ESC cancel) to start, stop, or cancel dictation seamlessly in any app.
15. As a user, I want reliable audio capture with 16kHz PCM normalization, WAV encoding, AEC reference queueing, noise reduction, live level metering, silence auto-stop, and long-recording segmentation without dropped words.
16. As a user, I want streaming text output with spoken self-correction cleaning, style-preserving polishing, fallback on polish failure, Simplified/Traditional Chinese conversion, and real-time translation (including Shift quick-translate).
17. As a desktop user, I want accurate text insertion at the active cursor (including terminals) with focus/selection receipt verification that prevents focus drift and duplicate delivery, safely falling back to clipboard with a clear notification when direct insertion is unavailable.
18. As a user, I want voice activation and mid-session style/translation targeting so that continuous dictation stays fluid.

### 5. Style Packs, Vocabulary, Auto-Correction Learning, & History
19. As a user, I want to create, edit, import/export, hotkey-switch, and auto-route style packs by foreground application or browser scene (with per-session auto-style skip), so that tone adapts automatically per app.
20. As a user, I want to manage personal dictionary entries, vocabulary presets, and correction rules, and have the app observe my post-insertion manual edits (minimal diff extraction) to suggest new vocabulary and correction rules automatically.
21. As a user, I want to search and manage dictation history, play back retained recordings with retention cleanup policies, and re-transcribe or re-polish past items using alternative channels.
22. As a user, I want daily activity statistics (word counts, durations) and a per-provider usage ledger.

### 6. Selection Voice, QA, Coding Agent, Less Computer, & Remote Input
23. As a desktop user, I want to select text in any app, issue a voice rewrite/polish/translate instruction, review a minimal-diff preview, and safely apply or restore the original text without stale-selection corruption.
24. As a user, I want multi-turn Ask/QA voice-or-text assistance with context, attachments, and optional web search fallback.
25. As a developer user, I want Coding Agent execution and Less Computer voice actions guarded by command risk assessment and MCP server health checks.
26. As a cross-device user, I want constant-time pairing PIN authentication and sequenced remote audio frame streaming so a phone or remote device can dictate into my desktop.

### 7. E2EE Cloud Sync & Style-Pack Marketplace
27. As a multi-device user, I want post-quantum hybrid end-to-end encrypted sync (Epsilon+) over official storage or custom HTTPS WebDAV with selectable scopes (core data, history/activity, opt-in credentials), device pairing, recovery phrase handling, and device revocation across desktop and mobile.
28. As a user, I want explicit sync disclosure consent (pausing sync until accepted; disconnecting clears local sync state while preserving local data).
29. As a community user, I want GitHub OAuth device-flow login to browse, search, like, download, upload, and manage style packs on the existing online marketplace service.

### 8. Onboarding, Permissions, Settings, Updates, 1:1 UI, & Official OS Standards
30. As a desktop user, I want 1:1 visual and interaction parity across all existing views and overlays (floating capsule & style menu, overview, history & playback, styles & auto-routing split view, vocabulary & corrections, translation, usage, settings, existing onboarding, selection-voice preview overlay, tray, and notifications).
31. As a desktop user, I want clear startup permission gating per platform, predictable settings effect plans with conflict handling, single-instance CLI intent dispatch, and signed desktop update verification.
32. As a cross-platform desktop user, I want OpenLess to strictly obey official OS HIG, standard directories (macOS `~/Library/{Caches,Application Support,Logs}/<BundleID>/`, Windows `%LOCALAPPDATA%`/`%APPDATA%`, Linux XDG), window chrome geometry (e.g., macOS top-left traffic lights), and proper app identity/startup registration (macOS `.app` bundle with `.icns` icon + `SMAppService.mainApp`, eliminating raw `exec` icons and magnifying glasses in Login Items).
33. As a maintainer, I want all desktop views built strictly on `desktop-ui-kit` and `CoreFacade` with zero business logic in UI code and strict per-platform directory ownership, making future UX iterations (such as `#1757`–`#1763`) trivial to build later.

### 9. TDD-First Completion, Clean Cloud CI, & Phase 2 Extension
34. As a project owner, I want all source code, local TDD suites, official-release compatibility checks, and OS standard verifications proven solid first, followed by a dedicated brand-new GitHub Actions CI/workflow run to full green, centralized acceptance on a single SHA-256 macOS DMG artifact, and a frozen FFI/ABI contract for Phase 2 iOS/HarmonyOS/Android thin shells.

---

## Implementation Decisions

### 1. Three-Layer DIP Architecture & Per-Platform Directory Ownership
- **Domain (`crates/domain/*`)**: Pure Rust business crates owning models, state machines, rules, and outgoing Port Traits. Zero UI/DB/HTTP/OS dependencies.
- **Application (`crates/application`)**: Composes domain crates and abstract ports; exposes the single versioned `CoreFacade` (commands, snapshots, event stream). Never depends on concrete adapters.
- **Adapters (`crates/adapters/*`)**: Dedicated crates per concern (`storage`, `credentials`, `providers`, `sync`, `marketplace`, `desktop-ui-kit`, `desktop-views`, `os-macos`, `os-windows`, `os-linux`). Every platform's code, packaging manifests, icons, and metadata stay strictly inside its platform directory.
- **Composition Root (`apps/desktop`)**: Minimal executable entry wiring adapters into `application`.
- **Static assets strategy**: Prioritize clean source architecture first; migrate icons, locales, prompts, and static metadata cleanly on demand during UI/assembly integration (Ticket 09 / 13).

### 2. Deep Modules & Parallel-First Contract Design
- Every crate exposes a narrow, deep interface passing the deletion test; internal complexity stays private.
- All external dependencies are injected across seams; pure functions return results rather than mutating external state.
- Ticket 01 freezes all abstract ports and `CoreFacade`, and pre-registers empty workspace crate stubs so Wave 2's 9 tickets (`02`–`09` + `12`) develop in parallel with zero file overlap.

### 3. Minimal Dependencies & Audited Reuse
- **Single-source dependency manifest**: Root `Cargo.toml` `[workspace.dependencies]` and `[patch.crates-io]` are the sole dependency truth; member crates use `{ workspace = true }`.
- **Audited reuse (approved in Ticket 01)**:
  - Reuse the already-clean E2EE sync crates `sync-protocol` (Epsilon+) and `sync-client` (`SyncEngine`), while **completely rewriting** the tangled client-side sync adapter formerly embedded in legacy `core`.
  - Reuse only essential minimal `vendor/` patches from commit `8bc4fc47` (e.g., GPUI floating overlay rendering patches, CPAL audio patches) with documented rationale; never hand-roll crypto/TLS, SQLite, or Chinese IME input engines.

### 4. Official-Release Compatibility & Platform Official Standards
- **Official-release compatibility**: Design clean internal schemas while implementing an idempotent, failure-safe automatic migrator in `adapters/storage` for legacy official-release preferences, SQLite records, and OS keychain keys; re-verify end-to-end in Ticket 13/14. Keep online style-pack marketplace protocol compatible.
- **Official OS standards**: Enforce Apple HIG (traffic-light geometry, standard `~/Library/*` directories, proper `.app` bundle + `.icns` + `SMAppService.mainApp`), Microsoft Windows guidelines (`%LOCALAPPDATA%`/`%APPDATA%`, DPI, standard startup/icon metadata), and Linux XDG specifications. Legacy source is strictly a functional reference—never copy legacy shortcuts.

### 5. Context Fencing & Wave Sequencing
- Publish only this `SPEC.md` as the single cloud GitHub issue; keep all 14 sub-tickets local under `issues/`.
- Every ticket enforces a strict read-only whitelist plus targeted local Git fallback (`refactor/l0-clean-slate` and `8bc4fc47`, never switching away from `main`, never reading unrelated tickets, external paths, or cloud legacy README/issues).
- Complete all source code and local TDD verification (Tickets 01–13) before creating the brand-new cloud CI/workflow and final DMG acceptance (Ticket 14).

---

## Testing Decisions

### Three High-Level Test Seams
1. **Seam 1 (Module Port Seams & Top-Level `CoreFacade`)**:
   - In Wave 2, each domain/adapter crate runs black-box TDD across its narrow public interface with in-memory fakes.
   - In Wave 3 (Ticket 10), `crates/application` runs integrated cross-domain black-box TDD across the single `CoreFacade` seam.
2. **Seam 2 (API-Driven Desktop UI Seam)**:
   - `desktop-ui-kit` and `desktop-views` run against a fake `CoreFacade` to verify 1:1 interaction flows, routing, state binding, keyboard/accessibility semantics, and zero business logic in UI code.
3. **Seam 3 (OS Adapter Contracts -> Local Assembly -> Brand-New CI & Single-Artifact DMG)**:
   - Thin OS adapters run isolated platform-standard contract tests (isolated temp dirs/prefs; serialized foreground focus/paste tests stopping immediately on target loss).
   - After Ticket 13 proves all code and TDD solid locally, Ticket 14 builds a clean cloud CI/workflow, runs it once to full green, and verifies all features on one single SHA-256 macOS DMG artifact (honestly marking Windows/Linux runtime-only checks as pending their respective native hosts).

### Test Quality Rules
- Every acceptance criterion requires real **red-then-green** TDD evidence.
- Test observable external behavior only—zero source-string assertions, file-path assertions, or trivial tautologies.
- Do not carry over any of the 4,800+ legacy tests; use isolated temp directories and limit Cargo concurrency (`--jobs 4`) on Mac.

---

## Out of Scope

1. **Desktop onboarding & provider-config UX redesign (`#1757`–`#1763`, including external frosted Key guide card)**: Deferred to the next iteration once this clean 1:1 architecture is stable.
2. **Full Phase 2 mobile native implementations (iOS / HarmonyOS / Android)**: Phase 1 guarantees a single shared Rust core and freezes the cross-platform FFI/ABI contract in Ticket 14; mobile thin shells (such as iOS Swift floating overlays) follow feature-by-feature in Phase 2.
3. **Online backend server repositories**: `openless-cloud-sync` and `openless-marketplace` server repos are out of scope (client keeps protocol compatibility).
4. **Re-implementing proven low-level infrastructure**: No custom crypto/TLS, SQLite, Chinese IME text engine, or speech inference engine.
5. **Native GUI verification of Windows/Linux on a macOS host**: Only cross-platform logic/compile checks run on Mac; native Windows/Linux runtime checks remain explicitly marked pending their native environments.

---

## Further Notes

- **Local Read-Only Git References** (all inside local `.git`, zero external paths; never copy legacy structure; never `git checkout` away from `main`):
  - Pure-source reference branch: `refactor/l0-clean-slate` (`git ls-tree -r --name-only refactor/l0-clean-slate` / `git show refactor/l0-clean-slate:<path>`);
  - Pre-cleanup baseline commit: `8bc4fc47` (`refactor/l0-clean-slate~1`, for read-only inspection of `vendor/` patch notes, `[patch.crates-io]`, static assets, and packaging closure via `git show 8bc4fc47:<path>`);
  - **Fallback rule**: If an expected path differs slightly, targeted keyword search via `git ls-tree` inside these local Git refs is permitted, while unrelated modules, other local tickets, external directories, and cloud legacy README/issues remain strictly off-limits.
- **Canonical Glossary**: Provider (AI service/local engine), Channel (saved provider configuration with priority/failover), Pipeline (Traditional / Multimodal / DeepSeek Unified), Style Pack.
- **Parallel Wave Map**: See `issues/README.md`.
