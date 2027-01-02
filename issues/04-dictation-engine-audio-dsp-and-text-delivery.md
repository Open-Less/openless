# 04: Dictation Engine, Audio DSP, & Text Delivery Policies

**Wave:** Wave 2 (Runs in parallel with `02`–`03`, `05`–`09`, and `12`; zero crate overlap)
**Layer:** Domain Layer (`crates/domain/dictation`)

**What to build:**
Build the pure-domain core dictation engine as a cohesive Deep Module: hotkey state machine, audio DSP normalization and segmentation, transcription/polishing/cleaning pipeline, Simplified/Traditional conversion and real-time translation, and safe text-delivery state machine that prevents focus drift and duplicate insertion. Inject all external capabilities (audio, ASR, polish, text insertion, clipboard, clock) across Ticket 01's abstract ports for fast, deterministic TDD.

Core behaviors:
1. **Dictation Lifecycle State Machine & Hotkey Interpreter**:
   - Support hold-to-talk, toggle, double-tap, left/right modifier distinction, ESC cancel, and voice activation.
   - Enforce deterministic state transitions (Idle -> Recording -> Processing -> Delivering -> Done/Cancelled/Failed) immune to duplicate or racing key events.
2. **Pure Audio DSP Pipeline**:
   - 16kHz PCM normalization, WAV encoding, AEC reference queue management, noise-reduction config, live level metering, silence auto-stop, and long-recording lossless chunk stitching.
3. **Cleaning, Polishing, & Translation**:
   - Preserve style-pack constraints, handle polish-failure fallback cleanly, apply spoken self-correction cleaning, Simplified/Traditional Chinese conversion, and target-language translation (including Shift quick-translate).
4. **Safe Text Delivery & Receipt Verification**:
   - Streaming insertion with final flush, terminal-mode delivery rules, cursor/selection receipt verification preventing focus drift and duplicate writes, and automatic clipboard fallback with structured user notification.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 contracts and this ticket's crate stub; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for dictation engine, hotkey interpreter, audio DSP, silence auto-stop/long recording, output cleaning, Shift translation, and text delivery behavior (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues/PRs; unrelated UI, sync, or OS window modules.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests across `domain/dictation`'s narrow interface with in-memory fake ports, providing red-then-green evidence.
- [ ] Verify all activation modes (hold, toggle, double-tap, voice activation, silence auto-stop, ESC cancel) and long-recording chunk stitching without dropped text.
- [ ] Verify PCM normalization, WAV encoding, streaming flush, spoken self-correction cleaning, Simplified/Traditional conversion, and real-time / Shift translation.
- [ ] Verify focus-drift rejection, terminal delivery mode, duplicate-delivery prevention, and safe clipboard fallback so no failure path silently drops text.
- [ ] Keep `domain/dictation` 100% platform-agnostic with zero I/O, UI, or OS dependencies.
