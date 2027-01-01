# OpenLess Local Issue Board & Parallel Execution DAG

> **Why massive parallelism works here:**
> Strict **Dependency Inversion (DIP)** and **Deep-Module Seams** allow Ticket `01` to freeze all shared domain types, outgoing abstract Port Traits, the single `CoreFacade` contract, and pre-registered empty workspace crate stubs. Once `01` is approved, **all 9 tickets in Wave 2 (`02`–`09` + `12`) have zero inter-dependencies and zero overlapping crate directories**, enabling safe parallel development.

---

## 5-Wave Parallel Dependency Graph (DAG)

```mermaid
flowchart TD
    subgraph W1["Wave 1 · Architecture Gate (1 ticket — approve before Wave 2)"]
        T01["01 Three-Layer Blueprint, Abstract Contracts & Empty Skeleton"]
    end

    subgraph W2["Wave 2 · Massive Parallel Build (up to 9 tickets simultaneously, zero crate overlap)"]
        T02["02 Storage, Credentials & Legacy Migration"]
        T03["03 Provider Registry, Failover & Local ASR"]
        T04["04 Dictation Engine, Audio DSP & Text Delivery"]
        T05["05 Styles, Vocabulary, Corrections & History"]
        T06["06 Selection Voice, QA, Coding Agent & Remote"]
        T07["07 E2EE Cloud Sync Re-Integration & Marketplace"]
        T08["08 Onboarding, Permissions, Settings & Updates"]
        T09["09 Desktop UI Kit & API Client Base"]
        T12["12 Desktop OS Adapters (macOS/Win/Linux) & Packaging"]
    end

    subgraph W3["Wave 3 · Composition & 1:1 Desktop Views (2 tickets in parallel)"]
        T10["10 Application Composition & Cross-Domain Integration TDD"]
        T11["11 All Desktop Views & Floating Capsule 1:1 Parity"]
    end

    subgraph W4["Wave 4 · Desktop Assembly, Static Assets & Local Verification"]
        T13["13 Desktop Root Assembly, Compatibility & Local QA"]
    end

    subgraph W5["Wave 5 · Brand-New Cloud CI/Workflow & Single-Artifact DMG Release"]
        T14["14 Clean Cloud CI/Workflow, Single DMG Acceptance & Mobile FFI Freeze"]
    end

    T01 --> T02
    T01 --> T03
    T01 --> T04
    T01 --> T05
    T01 --> T06
    T01 --> T07
    T01 --> T08
    T01 --> T09
    T01 --> T12

    T02 --> T10
    T03 --> T10
    T04 --> T10
    T05 --> T10
    T06 --> T10
    T07 --> T10
    T08 --> T10

    T09 --> T11

    T10 --> T13
    T11 --> T13
    T12 --> T13

    T13 --> T14
```

---

## Wave & Dependency Matrix (14 Local Issues)

| Wave | Parallelism | ID | File | Layer / Independent Crate Scope | Blocked by |
|---|---|---|---|---|---|
| Wave 1 | 1 (Gate) | 01 | `01-architecture-blueprint-and-workspace-skeleton.md` | Root contracts & workspace stubs | None |
| Wave 2 | **9-way parallel** | 02 | `02-storage-credentials-and-legacy-migration.md` | `adapters/storage` + `adapters/credentials` | 01 |
| Wave 2 | **9-way parallel** | 03 | `03-provider-registry-channels-and-local-asr.md` | `domain/providers` + `adapters/providers` | 01 |
| Wave 2 | **9-way parallel** | 04 | `04-dictation-engine-audio-dsp-and-text-delivery.md` | `domain/dictation` | 01 |
| Wave 2 | **9-way parallel** | 05 | `05-styles-vocabulary-correction-and-history.md` | `domain/knowledge` + `domain/history` | 01 |
| Wave 2 | **9-way parallel** | 06 | `06-selection-voice-qa-coding-agent-and-remote.md` | `domain/assist` + `domain/remote` | 01 |
| Wave 2 | **9-way parallel** | 07 | `07-cloud-sync-and-marketplace-integration.md` | `adapters/sync` + `adapters/marketplace` | 01 |
| Wave 2 | **9-way parallel** | 08 | `08-onboarding-permissions-settings-and-updates.md` | `domain/lifecycle` | 01 |
| Wave 2 | **9-way parallel** | 09 | `09-desktop-ui-kit-and-core-api-client.md` | `adapters/desktop-ui-kit` | 01 |
| Wave 2 | **9-way parallel** | 12 | `12-desktop-os-adapters-macos-windows-linux.md` | `adapters/os-{macos,windows,linux}` | 01 |
| Wave 3 | **2-way parallel** | 10 | `10-application-composition-and-integration-tdd.md` | `crates/application` | 02, 03, 04, 05, 06, 07, 08 |
| Wave 3 | **2-way parallel** | 11 | `11-desktop-views-1to1-parity.md` | `adapters/desktop-views` | 09 |
| Wave 4 | 1 (Code QA) | 13 | `13-desktop-assembly-assets-and-local-verification.md` | `apps/desktop` + `shared/` | 10, 11, 12 |
| Wave 5 | 1 (CI & DMG) | 14 | `14-cloud-ci-workflow-and-final-dmg-release.md` | `.github/workflows/` + FFI contract | 13 |

---

## Parallel Execution & Mac Resource Rules

1. **Zero merge-conflict design**: Ticket `01` pre-registers every member crate stub in root `Cargo.toml`. Each Wave 2 worker edits only its assigned crate directory and reports any newly needed third-party crates for single-pass consolidation into root `[workspace.dependencies]` at wave merge.
2. **Protect the Mac**: While multiple workers may edit code in parallel, stagger Cargo compilation/test runs (`--jobs 4`) and share a target cache—never run multiple cold Rust builds simultaneously.
3. **Code & TDD first, CI second**: Waves 1–4 verify all source code, architecture acyclicity, official-release compatibility, and OS standards locally. Wave 5 (`14`) then builds a brand-new minimal cloud CI/workflow from scratch.
