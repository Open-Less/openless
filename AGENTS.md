# OpenLess Engineering Rules

This file is the single permanent rulebook for the repository. Before starting any task, read this file, `SPEC.md`, and your assigned local ticket `issues/<NN>-*.md`.

## Architecture (Three Layers + Dependency Inversion)

All business logic lives in one shared Rust core. Every platform (desktop today; iOS, HarmonyOS, and Android in Phase 2) shares this single core; never maintain parallel business cores. Enforce the **Dependency Inversion Principle (DIP)** strictly: high-level modules do not depend on low-level concrete modules—both depend on abstractions; abstractions do not depend on details—details depend on abstractions.

```
adapters/* & apps/*  --(implement abstractions / call facade)-->  application  --(orchestrate use cases)-->  domain/*
(details: UI/OS/DB/HTTP)                                           (composition & facade)                    (pure domain & ports)
```

1. **Domain Layer (`crates/domain/*`)**: Owns domain models, state machines, pure business rules, and outgoing abstract Ports/Seams. Zero UI framework, database, HTTP, or OS dependencies.
2. **Application Layer (`crates/application`)**: Composes domain modules and abstract ports into end-to-end use cases and exposes the single top-level `CoreFacade` (minimal commands, snapshots, and event stream) for all clients. Depends only on domain crates and abstract ports, never on concrete adapters.
3. **Adapter Layer (`crates/adapters/*`)**: Implements domain/application ports. **All platform-specific code, packaging manifests, icons, and metadata must live strictly in their corresponding platform directory**—never mixed across platforms or leaked into the core. Desktop UI keeps 1:1 visual and interaction parity with the existing product while rebuilding internals into a clean, componentized, API-driven shell with zero business logic. Third-party UI/IME libraries may be imported only inside `desktop-ui-kit`.
4. **Composition Root (`apps/desktop` and future host entrypoints)**: Minimal executable wiring layer that injects concrete adapters into `application` and boots the host.

## Target Directory Layout

Design the directory tree to be **easy to maintain, easy to locate, cheap to read, and non-entangled**. Slice vertically by business domain into independent crates so the Rust compiler enforces zero dependency cycles (`SCC = 0`). Add crates freely as needed without any whitelist gate.

```text
Cargo.toml                    # Single source of truth: [workspace.dependencies] and [patch.crates-io]
AGENTS.md                     # This file (sole permanent rulebook)
SPEC.md                       # Master specification (mirrors the single cloud GitHub issue)
issues/                       # Local standalone ticket files (one ticket per file)
crates/
  domain/                     # Pure domain models, rules, and abstract ports (one crate per domain)
    <feature>/
  application/                # Use-case composition and the single CoreFacade
  adapters/                   # All concrete implementations (details depend on abstractions)
    storage/                  # Clean local storage + lossless automatic legacy migration
    credentials/              # OS keychain / secure credential storage adapter
    providers/                # Cloud AI provider transports + local ASR runtime adapter
    sync/                     # Audited E2EE sync engine + clean decoupled sync adapter
    marketplace/              # Style-pack marketplace online protocol adapter
    desktop-ui-kit/           # Unified desktop UI kit (sole wrapper for third-party UI/IME libs)
    desktop-views/            # 1:1 desktop pages and floating capsule (pure API-driven, zero business logic)
    os-macos/                 # macOS-only system adapters, HIG/bundle/SMAppService compliance
    os-windows/               # Windows-only system adapters, DPI/registry/packaging compliance
    os-linux/                 # Linux-only system adapters, XDG/IME compliance
apps/
  desktop/                    # Minimal desktop Composition Root + per-platform packaging manifests
platforms/                    # Phase 2 mobile thin shells (ios/android/harmony, sharing the same Rust core)
shared/                       # Cross-platform static runtime assets (icons, locales, prompts; migrated on demand once source is solid)
```

## Official Platform Standards & HIG Compliance (Mandatory)

Every platform must follow its **official developer documentation, Human Interface Guidelines (HIG), standard filesystem layout, and OS lifecycle APIs**, verified by platform-standard tests. Never copy ad-hoc workarounds from legacy code:

- **macOS (Apple HIG & Official macOS APIs)**:
  - **Window & chrome**: Top-left traffic-light button geometry, margins, titlebar height, safe areas, and native vibrancy must match Apple HIG.
  - **Standard directories**: Caches in `~/Library/Caches/<BundleID>/`, app data in `~/Library/Application Support/<BundleID>/`, logs in `~/Library/Logs/<BundleID>/`, preferences via standard macOS storage.
  - **App identity, icon, & login items**: Must run as a proper `.app` bundle with complete `Info.plist`, `.icns` app icon, `CFBundleIdentifier`, and signing identity. Launch-at-login must use **`SMAppService.mainApp`**—never write raw-executable `~/Library/LaunchAgents/*.plist` via third-party crates like `auto-launch` (which causes macOS System Settings -> Login Items to show a broken black `exec` icon, bare `openless` label, and a magnifying glass button).
- **Windows (Microsoft Official Guidelines)**:
  - Follow standard directories (`%LOCALAPPDATA%` / `%APPDATA%`), multi-monitor DPI awareness, proper executable icon metadata, and standard startup registration.
- **Linux (freedesktop / XDG Specifications)**:
  - Follow XDG Base Directory (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`), XDG Autostart `.desktop`, and desktop icon entry standards.
- **Phase 2 Mobile (iOS / HarmonyOS / Android)**: Follow Apple iOS HIG, HarmonyOS, and Android official directory, permission, extension, and signing standards respectively.

## Module Design Principles (Deep Modules)

- **Deep modules (simple interface, deep functionality)**: Expose small, stable interfaces (few methods, simple parameters, clear invariants) while hiding internal complexity and state behind them. Apply the deletion test to eliminate shallow pass-through wrappers.
- **Seams & dependency injection**: Inject all external dependencies across seams; never instantiate concrete I/O inside business modules. Prefer returning pure results over mutating external state. Create a seam only where implementations genuinely vary or external I/O must be isolated.
- **Minimal, transparent dependencies**: Defer external dependencies from the inside out. Declare all third-party versions, features, and internal crate paths once in root `Cargo.toml` `[workspace.dependencies]`; member crates must use `{ workspace = true }`. Reuse proven libraries; never hand-roll crypto/TLS, SQLite, or Chinese IME input engines.

## Goal-Driven TDD & Official Release Compatibility

- **The interface is the test surface**: Write black-box tests at the highest seam (`CoreFacade` or module port interface) using in-memory fakes, plus platform-standard contract tests.
- **Red-Green-Refactor**: Write behavior tests matching ticket acceptance criteria first, run and observe them fail (red), implement until green, then clean up while staying green.
- **Behavior-only assertions**: Every test traces to a real product requirement. Never write source-string assertions, file-path assertions, or tautological tests. Run all tests against isolated temporary directories and synthetic data—never touch real user data.
- **Official release compatibility**: Preserve lossless upgrade compatibility for existing official-release users (settings, OS keychain secrets, SQLite history/dictionary/corrections/styles, and marketplace online protocol), verified both at implementation and in dedicated final compatibility checks.

## Context Fence & Reference Discipline

- **Legacy source is a functional reference only—never copy bad implementations**: When clarifying behavior, consult legacy source solely to understand *what* product feature is required; implement *how* cleanly from scratch using these rules and official platform standards.
- **Strict read-only whitelist & targeted fallback**: Each session may read only `AGENTS.md`, `SPEC.md`, its assigned `issues/<NN>-*.md`, completed public interfaces in this branch, and the local read-only Git refs specified in its ticket (`refactor/l0-clean-slate` via `git ls-tree` / `git show`, and `8bc4fc47` / `refactor/l0-clean-slate~1` for `vendor/` patches, packaging, and static assets—**never run `git checkout` away from `main`**). If an expected path differs slightly, targeted keyword lookup via `git ls-tree` inside those local Git refs is allowed, but never browse unrelated modules, other local tickets, external directories outside the repo, or GitHub cloud legacy README/issues/PRs.
- **Mac resource protection & delivery cadence**: During parallel development, run only static checks, small prototypes, and targeted tests (limit Cargo concurrency, e.g. `--jobs 4`; merge overlapping multi-step assertions). Never package full DMGs per ticket. Only after all source code and TDD checks pass locally, build the brand-new cloud CI/workflow, run it to full green once, and verify all features on one single build artifact.
- **Escalate before crossing scope**: For any unauthorized UX change, protocol change, or major architectural trade-off, stop and ask one question at a time with 2–4 mutually exclusive options, marking the recommended choice with a one-sentence rationale. Never push or modify remote GitHub resources without explicit approval.
