# 09: Unified Desktop UI Kit & Pure API-Driven Frontend Client Base

**Wave:** Wave 2 (Runs in parallel with `02`–`08` and `12`; zero crate overlap)
**Layer:** Adapter Layer (`crates/adapters/desktop-ui-kit`)

**What to build:**
Build the unified, componentized, strictly API-driven desktop frontend foundation (`desktop-ui-kit`): pull in only the Ticket-01-audited GPUI rendering base and minimal necessary patches, isolate third-party UI/IME input components (such as Chinese IME text input) completely inside `desktop-ui-kit`, and expose a minimal, consistent component API plus the core-facade event bridge. Focus on clean component architecture and communication; final static visual assets (icons, full locale bundles) are migrated cleanly in Ticket 13.

Core behaviors:
1. **Encapsulated Rendering Engine & Third-Party UI Isolation**:
   - Apply only the minimal Ticket-01-approved GPUI rendering patches via `[patch.crates-io]` with documented rationale.
   - Wrap third-party UI / Chinese IME input libraries strictly inside private adapters in `desktop-ui-kit`; never re-export third-party widget types publicly, guaranteeing at compile time that view crates cannot couple to third-party internals.
2. **Design Tokens, Themes, & Unified Components (1:1 Visual Parity + Official OS HIG)**:
   - Define color, typography, spacing, radius, light/dark theme, and motion tokens matching the existing desktop look-and-feel, while ensuring window chrome strictly obeys platform official HIG (e.g., macOS top-left traffic-light button size, margins, titlebar safe area, and native vibrancy; Windows titlebar and multi-monitor DPI scaling).
   - Provide clean, deep foundational widgets (buttons, text inputs, searchable dropdowns, dialogs, collapsible sections, list rows, tags, toast/notifications, empty states, skeletons, audio playback controls) with zero shallow wrappers or dead widgets.
3. **Pure API-Driven Core Client Shell**:
   - Depend exclusively on Ticket 01's `CoreFacade` contract to dispatch commands, subscribe to snapshots/events, replay missed event sequences, and coalesce high-frequency audio-level frames.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 `CoreFacade` contract, base-reuse audit report, and this ticket's crate stub; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` for desktop theme/tokens/base UI kit specs, plus read-only `git ls-tree` / `git show 8bc4fc47:<path>` (`refactor/l0-clean-slate~1`) solely for Ticket-01-approved GPUI `vendor/` patches (targeted keyword search inside these two local Git refs allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; unrelated backend domain modules.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests at Seam 2 (injected fake `CoreFacade`) with red-then-green evidence covering event sequence deduplication/replay, high-frequency meter coalescing, command dispatch, and unidirectional view-model sync.
- [ ] Prove at compile time that `desktop-ui-kit` exposes a clean self-owned interface with zero leaked third-party UI/IME library types.
- [ ] Match 1:1 visual tokens, themes, keyboard focus/accessibility semantics, and official OS window chrome HIG (including macOS traffic-light geometry) with zero dead widgets.
- [ ] Report new dependencies and GPUI patch entries for root `Cargo.toml` consolidation; pass targeted compile and tests with `--jobs 4`.
