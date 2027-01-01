# 11: All Desktop Views & Floating Capsule 1:1 Parity

**Wave:** Wave 3 (Runs in parallel with `10` as soon as `09` completes)
**Layer:** Adapter Layer (`crates/adapters/desktop-views`)

**What to build:**
Rebuild every existing OpenLess desktop page, floating overlay, and tray UI cleanly on top of `desktop-ui-kit` (Ticket 09) and the `CoreFacade` contract (Ticket 01). From the user's perspective, visual layout, polish, and interactions maintain 1:1 parity with the existing product (no unsolicited UX redesigns), while internally every view is a pure, API-driven, zero-business-logic shell.

Complete view & overlay coverage:
1. **Floating Capsule & Overlays**: Dictation status capsule (live audio meter, recording/processing/error states), capsule style quick-switcher menu, and selection-voice minimal-diff preview & confirm overlay.
2. **Main Window Navigation & All Pages**:
   - Overview;
   - History (full transcript scroll, search, audio playback, grouped batch actions, re-transcribe/re-polish);
   - Styles & Auto-Style Split View (built-in/custom packs, foreground-app auto-routing split view, marketplace entry);
   - Vocabulary & Corrections (dictionary terms, presets, auto-learned suggestions);
   - Translation;
   - Usage;
   - Settings (general, hotkeys, microphone selector & live monitor, providers & models, local ASR, E2EE cloud sync & consent disclosure, remote input, coding agent, advanced & updates);
   - Existing First-Run Guide (1:1 parity with existing onboarding & permission flow—do not mix in deferred `#1757`–`#1763` redesign).
3. **Global Shell Feedback**: System tray menu, notifications/toasts, and error-code-to-i18n message mapping.

**Blocked by:** 09: Unified Desktop UI Kit & Pure API-Driven Frontend Client Base

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 `CoreFacade` contract and Ticket 09 `desktop-ui-kit` public API; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly to check existing desktop view layouts and UX details for 1:1 visual parity (targeted keyword search for desktop UI views inside `refactor/l0-clean-slate` allowed if paths differ; never copy legacy state management or business logic; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues (explicitly forbidden to read `#1757`–`#1763`); legacy core business code and legacy tests.

**Status:** ready-for-agent

- [ ] Write black-box UI interaction and view-state TDD tests at Seam 2 (injected fake `CoreFacade`) with red-then-green evidence covering all pages, routing, capsule states, and core user flows.
- [ ] Verify 1:1 visual and interaction parity across all existing desktop views and overlays with zero missing features and zero unauthorized redesigns.
- [ ] Verify strict frontend/backend decoupling: zero business logic, zero direct storage/HTTP/keychain access, and zero direct imports of third-party UI/IME library types in `desktop-views`.
- [ ] Route all user-visible text through i18n keys (zero hardcoded strings) and preserve keyboard focus/navigation semantics.
- [ ] Pass targeted compile and tests with `--jobs 4`.
