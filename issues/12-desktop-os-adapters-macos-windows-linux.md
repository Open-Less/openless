# 12: Desktop OS Thin Adapters (macOS/Windows/Linux) & Clean Local Packaging

**Wave:** Wave 2 (Runs in parallel with `02`–`09`; depends solely on Ticket 01 abstract OS Ports)
**Layer:** Adapter Layer (`crates/adapters/os-macos`, `os-windows`, `os-linux` + per-platform packaging scripts)

**What to build:**
Implement ultra-thin, strictly standards-compliant native OS adapters for macOS, Windows, and Linux satisfying Ticket 01's abstract OS Ports—zero business logic or duplicated state machines in native code—and build clean, minimal local build & macOS DMG packaging scripts free of any legacy contract gates. Legacy source is solely a reference for *what* system capability is needed; implement *how* strictly per each platform's official standards.

Core behaviors:
1. **Per-Platform Thin OS Adapters (Strictly Placed in Own Platform Directories)**:
   - **Audio capture & playback**: Pull in only Ticket-01-audited audio foundations (e.g., essential CPAL patches) for microphone enumeration, recording, live level preview, and playback.
   - **Global hotkeys & input capture**: Native global hotkey listeners, left/right modifier side reporting, and recording ESC interception.
   - **Foreground context, focus, & text injection**: Foreground app identity & icons, cursor/selection capture, verified text insertion (including terminal compatibility), and clipboard fallback.
   - **Official OS Standards Compliance (Mandatory — Never Copy Legacy Shortcuts)**:
     - **Standard filesystem layout**: macOS `~/Library/Caches/<BundleID>/` (cache), `~/Library/Application Support/<BundleID>/` (app data), `~/Library/Logs/<BundleID>/` (logs); Windows `%LOCALAPPDATA%` / `%APPDATA%`; Linux XDG Base Directory (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`).
     - **App identity, icons, & launch-at-login**: macOS must run as a proper `.app` bundle (complete `Info.plist`, `.icns` icon, `CFBundleIdentifier`, signing identity) and register login items exclusively via **`SMAppService.mainApp`**—never use `auto-launch` or write raw-executable `~/Library/LaunchAgents/*.plist` (eliminating the broken black `exec` icon, bare `openless` label, and magnifying glass in macOS System Settings -> Login Items). Windows follows official startup & executable icon metadata standards; Linux follows XDG Autostart `.desktop` and icon entry standards.
     - **System integration**: OS permission checks & settings deep links, floating window/tray integration, external URL/file reveal, and Linux IME bridge.
2. **Clean Minimal Local Build & Packaging Scripts**:
   - Create clean local build and macOS App Bundle / DMG packaging entrypoints with zero legacy `scripts/contracts/` or whitelist gate references.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 OS Port contracts, base-reuse audit report, and this ticket's crate stubs; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` for platform OS capability requirements, plus read-only `git ls-tree` / `git show 8bc4fc47:<path>` (`refactor/l0-clean-slate~1`) solely for Ticket-01-approved audio `vendor/` patches and local packaging steps (targeted keyword search inside these two local Git refs allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; re-introducing any legacy contract or architecture-whitelist scripts.

**Status:** ready-for-agent

- [ ] `os-macos`, `os-windows`, and `os-linux` strictly implement Ticket 01 abstract OS Ports with zero duplicated business logic and strict per-platform directory placement.
- [ ] Write and pass isolated OS-adapter contract TDD tests (isolated temp dirs/prefs; serialized foreground focus/paste checks stopping immediately on target loss) with red-then-green evidence.
- [ ] Report platform dependencies for root `[workspace.dependencies]` consolidation and eliminate redundant glue crates (such as `auto-launch`).
- [ ] Pass platform-standard compliance tests: official cache/data/log paths, macOS `.app` bundle metadata/icon integrity and `SMAppService.mainApp` login registration (zero raw `exec` + magnifying glass issue), and Windows/Linux standard compliance.
- [ ] Verify clean local build & macOS DMG packaging scripts have zero broken imports and zero legacy contract references (defer actual full DMG build to Ticket 14).
- [ ] Report verification status honestly: include real macOS local compile/contract logs; mark Windows and Linux native runtime checks explicitly as pending their respective native hosts.
