# 02: Local Storage, OS Credentials, & Lossless Legacy Migration

**Wave:** Wave 2 (Runs in parallel with `03`–`09` and `12`; zero crate overlap)
**Layer:** Adapter Layer (`crates/adapters/storage` + `crates/adapters/credentials`)

**What to build:**
Implement the storage and credential Port Traits defined in Ticket 01 (details depend on abstractions): build a clean, extensible local storage layer, secure OS keychain credential storage, and an idempotent, failure-safe automatic migrator from existing official OpenLess releases. From the user's perspective, upgrading preserves all existing preferences, provider channels, OS keychain API keys, dictation history, personal dictionary, correction rules, and style packs with zero data loss or duplicate entries.

Core behaviors:
1. **Clean Local Storage Adapter (Deep Module)**:
   - Encapsulate SQLite schema, transactions, and preferences persistence behind Ticket 01's minimal `StoragePort` interface.
2. **OS Secure Credential Adapter**:
   - Implement `CredentialPort` with namespace isolation and metadata, ensuring API keys and sync secrets are stored exclusively in OS secure storage and never written in plaintext config files.
3. **Idempotent Official-Release Auto-Migrator**:
   - Detect legacy official-release local config files, SQLite databases, and legacy keychain keys; atomically migrate valid records into the new schema and credential namespace.
   - Repeated startups are strictly idempotent (no duplicate imports; never overwrite post-migration edits), and malformed or partial legacy records degrade safely without damaging source data.

**Blocked by:** 01: Three-Layer Architecture Blueprint, Deep-Module Contracts, & Minimal Workspace Skeleton

**Context Fence (Read-Only Whitelist & Restrictions):**
- **Allowed reads**: This file, `AGENTS.md`, `SPEC.md`, Ticket 01 abstract contracts and this ticket's crate stubs; read-only `git ls-tree` / `git show refactor/l0-clean-slate:<path>` strictly for legacy config formats, SQLite migration schemas, and legacy credential key formats (targeted keyword search inside `refactor/l0-clean-slate` allowed if paths differ; **never `git checkout` away from `main`**).
- **Strictly forbidden**: Other `issues/*.md` files; external directories outside this repo; GitHub cloud legacy README/issues/PRs; unrelated UI or business modules in reference refs.

**Status:** ready-for-agent

- [ ] Write black-box TDD tests across `StoragePort`, `CredentialPort`, and the migrator interface with red-then-green evidence.
- [ ] Verify 100% lossless migration using synthetic official-release fixtures covering preferences, channels, keychain keys, history, dictionary, correction rules, and style packs.
- [ ] Verify strict migration idempotency across repeated launches and non-destructive error handling on corrupted inputs.
- [ ] Maintain strict DIP: depend only on Ticket 01 contracts, never leak SQLite or OS keychain types into domain crates, and report new dependencies for root `[workspace.dependencies]` consolidation.
- [ ] Run all tests in isolated temporary directories (`--jobs 4`), never touching real host user data.
