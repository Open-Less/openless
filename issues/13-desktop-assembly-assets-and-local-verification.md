# 13: Desktop Composition Root Assembly, Static Assets, Compatibility Audit, & Local QA

**Wave:** Wave 4 (Source & TDD Sign-Off — prove 100% of code, architecture, and local tests are solid BEFORE authoring cloud CI in Wave 5)
**Layer:** Composition Root (`apps/desktop`) + Static Assets (`shared/`) + Whole-Repo Quality Audit

**What to build:**
Wire the composed Application Layer (`10`), 1:1 Desktop Views (`11`), and thin OS Adapters (`12`) inside the minimal `apps/desktop` Composition Root, migrate audited static runtime assets (icons, locales, runtime prompts, sync disclosure, `updater.pub`, version metadata), and execute full whole-repo architectural, dependency, official-release compatibility, and OS-standard verification locally. Stop upon sign-off so Ticket 14 can author the brand-new cloud CI/workflow on top of proven-solid code.

Core deliverables:
1. **Minimal Composition Root (`apps/desktop`)**:
   - Parse startup args, construct concrete platform adapters, inject them into `application`'s single `CoreFacade`, and launch the desktop UI host—zero business rules in `apps/desktop`.
2. **Audited Static Runtime Assets (`shared/`)**:
   - Migrate Ticket-01-approved static assets (app icons, `.icns`, `shared/locales`, runtime prompt `.md` files, style definitions, `sync-disclosure.json`, `updater.pub`, version & attribution metadata) and verify zero missing compile-time or runtime asset references.
3. **Whole-Repo Architecture, Dependency, Official-Release Compatibility, & OS-Standard Audit**:
   - Consolidate and deduplicate root `Cargo.toml` `[workspace.dependencies]` (zero member-defined versions; minimal `cargo tree --duplicates`).
   - Verify workspace crate dependency graph has zero cycles (`SCC = 0`), `crates/domain/*` has zero I/O/UI/OS dependencies, `desktop-views` has zero business logic or leaked third-party UI types, and every platform's code/assets live strictly in its platform directory.
   - Run a dedicated **Official-Release Backward Compatibility Audit** (verifying lossless automatic migration of official-release preferences, SQLite history/dictionary/corrections/styles, keychain secrets, and marketplace protocol compatibility) plus **macOS Official Standards Audit** (HIG traffic-light geometry, standard `~/Library/*` directories, proper `.app` bundle icon, and `SMAppService.mainApp`).
   - Pass the entire local automated TDD suite (`--jobs 4`) and verify core desktop launch & interaction in an isolated user profile on macOS.

**Blocked by:**
- 10: Application Layer Composition & Cross-Domain Integration TDD
- 11: All Desktop Views & Floating Capsule 1:1 Parity
- 12: Desktop OS Thin Adapters (macOS/Windows/Linux) & Clean Local Packaging

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, and all completed code in this `main` branch; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` and `git show 8bc4fc47:<path>` solely to migrate Ticket-01-approved pure static assets (targeted keyword search inside these two local Git refs allowed for static assets; **never `git checkout` away from `main`**).
- **Strictly forbidden**: `issues/14-*.md` (do not author cloud CI/workflows in this ticket); external directories; GitHub cloud legacy README, historical issues, or legacy workflow files.

**Status:** ready-for-agent

- [ ] `apps/desktop` Composition Root is minimal with zero business logic, builds cleanly on macOS, and launches with 1:1 desktop UI and floating capsule.
- [ ] All audited static assets (icons, locales, runtime prompts, sync disclosure, `updater.pub`) are migrated with zero broken compile-time or runtime asset references.
- [ ] Whole-repo audit passes: `SCC = 0`, strict three-layer DIP compliance, strict per-platform directory placement, and single-source root `[workspace.dependencies]` with zero member versions.
- [ ] Full automated TDD suite (`--jobs 4`) passes green alongside dedicated **Official-Release Compatibility** and **macOS Official Standards (HIG / directories / `.app` bundle icon / `SMAppService`)** verification logs.
- [ ] Stop and deliver sign-off report before unlocking Ticket 14 (cloud CI & final DMG delivery).
