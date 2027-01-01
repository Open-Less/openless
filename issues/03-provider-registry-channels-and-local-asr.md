# 03: Provider Registry, Multi-Channel Failover, & Local ASR Management

**Wave:** Wave 2 (Runs in parallel with `02`, `04`–`09`, and `12`; zero crate overlap)
**Layer:** Domain Layer (`crates/domain/providers`) + Adapter Layer (`crates/adapters/providers`)

**What to build:**
Rebuild the AI Provider capability registry, three-pipeline routing, multi-channel priority and failover rules, cloud provider transport adapter, and local ASR model store & runtime supervision as clean Deep Modules. Inject all external I/O across Ticket 01's abstract ports so full TDD runs independently with in-memory fakes.

Core behaviors:
1. **Provider Catalog & Structured Error Mapping (Domain)**:
   - Maintain cloud and local provider descriptors, auth requirements, endpoint security validation, connectivity probe evaluation, model list parsing, and clear structured error categories (auth 401/403, insufficient balance/quota 402, unactivated service, rate limit 429, timeout, unsafe endpoint).
2. **Three Pipelines & Multi-Channel Failover (Domain)**:
   - Support Traditional (ASR + LLM), Multimodal (Omni), and DeepSeek Unified Suite (isolated credentials + TTS).
   - Support multiple channels per role with enable/disable flags, priority ordering, failover to backup channels, and fallback to local backup ASR.
3. **Local ASR Model Store & Runtime Supervision (Adapter)**:
   - Support model catalog browsing, mirror selection, chunked download progress, path-traversal-safe archive extraction, storage rebinding, and local speech engine runtime leases (e.g., Sherpa-ONNX).

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 contracts and this ticket's crate stubs; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for provider rules, channel failover, DeepSeek suite, and local ASR model store/runtime behavior (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories; GitHub cloud legacy README/issues (explicitly forbidden to read `#1757`–`#1763`—this phase preserves 1:1 capabilities); unrelated UI or business modules.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests across this module's narrow public interface with in-memory fake transport/storage ports, providing red-then-green evidence.
- [ ] Verify Traditional, Multimodal, and DeepSeek Unified routing, channel priority ordering, disabled skipping, and local backup ASR failover.
- [ ] Verify connectivity tests, model fetching, unsafe endpoint rejection, and full structured error mapping.
- [ ] Verify local ASR download progress, checksum/validation rejection, path-traversal-safe extraction, storage rebinding, and runtime lease lifecycle.
- [ ] Keep `domain/providers` 100% free of HTTP/I/O dependencies; isolate concrete transport and engine adapters inside `adapters/providers` with zero shallow pass-through layers.
