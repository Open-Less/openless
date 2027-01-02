# Standalone Android JNI host — first vertical slice

This is **not a replacement ready for shipping**. It removes Tauri/Wry from this new crate's dependency tree and provides a real Core runtime/data vertical slice so Kotlin screens can be integrated incrementally. The stable IME has an optional native Application producer seam; without that owner its original JNI transport remains intact. Overlay source and legacy command ABIs are preserved, but unported operations explicitly fail; keeping symbols is not the same as keeping those features operational. Do not replace the legacy application's library in a user package yet.

## Ownership / bootstrap

`OpenLessNative.nativeInitialize(Context): String` caches Application context plus its ClassLoader, rejects the Android main thread, builds one Tokio runtime and one `OpenLessBackend`, opens existing Core repositories, calls real `backend.start()`, and subscribes to Core events. Initialization is serialized and failed construction is not stored in the singleton, allowing retry. A subsequent call must resolve the same private data root. Activity/Service unregister is intentionally unable to clear the Application-owned registration or stop Core.

`OpenLessNative.nativeInvoke(command: String, argsJson: String): String` also requires a worker thread and rejects non-object arguments. Returned JSON is exactly one of:

```json
{"ok":true,"value":{}}
{"ok":false,"error":"Unsupported: ... operation not performed"}
```

The first example's value is command-specific, not always an object. No secrets are included in error strings. Existing `nativeBackendSnapshot` keeps its separate ABI: `{contractVersion:"2.0.0",ok:boolean,payload:BackendSnapshot|null,error:string|null}`. Its `ok` describes Core lifecycle only, not full Android port availability; callers MUST also read `get_native_capabilities` before enabling voice/overlay/provider mutation.

## Binary distribution gate

A single Rust macro invocation declares the embedded ASCII record:

```text
OPENLESS_ANDROID_HOST_META_V1:{"schemaVersion":1,"phase":"repository-bootstrap","readyForDistribution":false}\0
```

The record is one immutable static byte sequence ending in a real NUL, not the two display characters `\\0`. Exported C getter `openless_android_host_metadata() -> const char*` keeps its address reachable through linking/LTO/strip. The byte prefix is part of the returned record. Runtime `get_host_port_status` and `get_native_capabilities` derive their top-level `schemaVersion`, `phase`, and `readyForDistribution` from that exact record; native capabilities' nested `portStatus` uses it too. There is no separate readiness constant to drift.

Current readiness is **false**. Packaging must reject missing/malformed/unknown-version metadata or readiness not exactly `true`, and must not infer readiness from Core lifecycle, an ABI symbol existing, or compilation succeeding. Compile/unit-test tasks may still run. Do not add a distribution override for this incomplete host. This marker is a safety contract rather than cryptographic attestation; authenticated release/signature checks remain separate.

## Exact command values

All values below are the `value` member of the common envelope. Names not in `get_native_capabilities.supportedCommands` fail.

| Command | Arguments | Value |
|---|---|---|
| `get_startup_snapshot` / `startup` | `{}` | `{contractVersion,backend:BackendSnapshot,preferences:UserPreferences,platform:PlatformCapabilities,portStatus}` |
| `get_backend_snapshot` | `{}` | Core `BackendSnapshot` |
| `get_native_capabilities` | `{}` | `{contractVersion,platform,supportedCommands:string[],writableSettingFields:string[],portStatus}` |
| `get_host_port_status` | `{}` | matrix object with `phase:"repository-bootstrap"` and named port states |
| `get_settings` | `{}` | Core `UserPreferences` (not wrapped in settings snapshot) |
| `get_settings_snapshot` | `{}` | `{preferences:UserPreferences,revision:u64}` |
| `update_setting_fields` | `{edits:{"/themeMode":"light"},expectedRevision:u64}` | `{preferences:UserPreferences,revision:u64}` after strict Core CAS transaction |
| `get_history` / `list_history` | `{}` | Core `DictationSession[]`, camelCase persisted wire fields |
| `get_history_count` | `{}` | integer count of retained history, **not lifetime usage** |
| `get_activity_stats` | `{}` | `ActivityDay[]`: `{date,count,chars,durationMs}` |
| `list_vocab` | `{}` | Core `DictionaryEntry[]`: `{id,phrase,note,enabled,hits,createdAt,...}` |
| `add_vocab` | `{phrase:string,note?:string}` | created Core `DictionaryEntry` |
| `update_vocab` | `{id:string,phrase:string}` | `null` only after real Core update |
| `remove_vocab` | `{id:string}` | `null` only after real Core removal |
| `set_vocab_enabled` | `{id:string,enabled:boolean}` | `null` only after real Core update |
| `list_correction_rules` | `{}` | Core `CorrectionRule[]` |
| `list_style_packs` | `{}` | Core `StylePack[]`, selected with existing prefs active ID |
| `get_native_styles_snapshot` / `get_native_style_detail` | `{}` / `{id}` | Host-gated Core snapshot / actual prompt, examples and metadata; no placeholder content |
| `set_native_style_enabled` / `reset_native_style_pack` / `remove_native_style_pack` | `{id, enabled}` / `{id}` | Core-owned enable/disable, builtin restore and imported-pack removal; returns current `StylePack[]` |
| `import_native_style_pack` | `{archiveBase64}` | Nonempty ZIP <=4 MiB, bounded decode plus full Core archive validation; returns imported pack and current styles; local user-selected file only |
| `list_channels` | `{kind:"asr"\|"llm",configuredOnly?:boolean}` | `{items:ChannelSummary[],total,activeChannelId:string\|null,activeChannelReady:boolean}` from the existing v2 vault; active identity follows Core's unfiltered enabled order, and an unconfigured active channel is retained with a warning |
| `list_provider_descriptors` | `{kind:"asr"\|"llm"\|"omni"}` | Core descriptor catalogue; never treat this as the added-channel list |
| `get_credentials` | `{}` | Core `CredentialsStatus`, configuration facts only, not loaded audio/inference readiness |
| `set_credential` | `{account:string,provider:string,value:nonempty string}` | Core `CredentialsStatus` after verified encrypted persistence |
| `remove_credential` | `{account:string,provider:string}` | Core `CredentialsStatus` after verified encrypted removal |
| `create_channel` | `{kind:"asr"\|"llm",providerType:string,name?:string}` | Core-created channel ID string (then list the channels) |
| `rename_channel` | `{kind,id,name}` | `null` after Core metadata commit |
| `delete_channel` | `{kind,id}` | `null` after Core metadata/secret removal |
| `delete_channel_if_blank` | `{kind,id}` | boolean; conditional cleanup serialized with secret writes |
| `set_channel_enabled` | `{kind,id,enabled:boolean}` | `null` after Core metadata commit |
| `reorder_channels` | `{kind,ids:string[]}` | `null` after Core metadata commit |
| `record_channel_test` | `{kind,id,ok:boolean,latencyMs?:u32,error?:string}` | `null` after storing test metadata; does NOT perform a network validation |

Preference writes use the explicit path allowlist in `lib.rs`; an empty edit set, missing CAS revision or unknown path fails. Privacy and advanced text processing accept `/cursorContextEnabled` (boolean), `/polishSkipMaxChars` (integer 0–50), `/polishContextWindowMinutes` (integer 0–60), and `/polishStrategyEnabled` (boolean), through the same strict Core CAS as other settings. Disabling cursor context prevents IME context capture and uses Core's permission revocation for requests already in flight. Kotlin owns publishing the resolved theme into existing `openless_ime_ui.theme_mode`, as the old WebView polling has not been retained. No full preference replacement command is exposed.

Clipboard JNI `nativeVocabularyPhrases`, `nativeAddVocabularyWord`, and `nativeRemoveVocabularyWord` use Core dictionary storage. Listing returns a JSON phrase array; removal deletes every exact-phrase match by Core entry ID. Failures throw to the caller, and the clipboard presents unknown state rather than treating an unreadable dictionary as empty.

Preference document identity: `get_settings_snapshot` and `update_setting_fields` share a per-Host `preferences_command_gate`. The update gate covers patch-on-current, strict expected-revision commit, and serialization of the returned preferences/revision pair; a competing worker cannot advance revision between those operands. Startup's short preferences + backend-revision read joins this gate too. It does **not** wrap initialization, Java/Vault calls, channel reads, unrelated dispatcher branches, or event delivery. This is a host-command consistency boundary, not a claim that Core gained a globally atomic snapshot API. All future host preference mutations (including restore/provider/runtime effects once ported) must participate in the same gate or switch to a proper atomic Core API. Existing patch-on-current already protected unrelated fields; the fixed risk was old preferences paired with a later revision, not unrelated-field loss.

Core type definitions are authoritative: `app/crates/openless-core/src/api.rs` (`BackendSnapshot`), `types.rs` (`DictationSession`, `DictionaryEntry`), `activity.rs` (`ActivityDay`), `shared_types.rs` (`UserPreferences`), `credentials.rs` (`ChannelSummary`). No Kotlin heuristic fallback between these shapes is intended.

## Android account and encrypted cloud sync

Android account login now uses the Marketplace OAuth engine directly, not the E2EE sign-in facade. `cloud_sync_e2ee_begin_sign_in` retains its Android command name but returns `{authorizationSessionId,userCode,verificationUri,expiresAtEpochMillis,intervalSeconds}` only after Core securely persists the pending flow. `restore_native_sign_in` returns that public metadata or `null`; `cloud_sync_e2ee_poll_sign_in` returns signed-in account display login / pending / expired / denied, with no redundant sync-identity HTTP request. Device codes and tokens never cross this IPC. See `../ACCOUNT_LOGIN_AUDIT.md` for lifecycle ownership, failure analysis and prototype mapping.

Core opts into `github.device_flow` persistence only for a credential adapter that declares support. Android encrypts the complete pending flow (including a post-exchange/pre-verification checkpoint) in the independent, account-bound `pending-account-login.enc.json` envelope. Success, cancellation, denial and detected expiry remove it. Public UI restoration alone is never treated as a restored secret session.

The JNI host exports Core's existing protocol rather than implementing a second sync engine. `account_sync.rs::COMMANDS` is included in `get_native_capabilities.supportedCommands` and dispatched on the host executor. Existing GitHub device authorization, OAuth status/logout, custom HTTPS server/token configuration and legacy metadata-only checking remain available.

| Command | Arguments | Value |
|---|---|---|
| `cloud_sync_e2ee_status` | `{}` | Core `EncryptedSyncStatus` plus legacy metadata eligibility |
| `cloud_sync_e2ee_prepare_enable` | `{consentVersion,expectedScope?:{serviceOrigin,accountId,vaultId}}` | `{nextStep,status}` after explicit full-snapshot consent |
| `cloud_sync_e2ee_create` | `{password,passwordConfirmation,rememberKey,consentVersion,observedRevision}` | Core status |
| `cloud_sync_e2ee_unlock` | `{password,rememberKey}` | Core status |
| `cloud_sync_e2ee_change_password` | `{currentPassword,newPassword,confirmation,rememberKey}` | Core status |
| `cloud_sync_e2ee_lock` / `cloud_sync_e2ee_sync_now` | `{}` | Core status |
| `cloud_sync_e2ee_set_enabled` | `{enabled:boolean}` | Core status |
| `cloud_sync_e2ee_cancel` | `{taskId}` | Core status |
| `cloud_sync_e2ee_preview_restore` | `{observedRevision}` | Actual Core counts, conflicts and opaque `previewId` |
| `cloud_sync_e2ee_apply_restore` | `{previewId,mode:"merge"\|"replace"\|"keep_local",conflictChoices:[{id,side:"local"\|"cloud"}]}` | Core status |
| `cloud_sync_e2ee_delete_remote` | `{expectedVaultId,observedRevision,confirmed:boolean}` | Core status |

Use `encrypted-full-snapshot-v2` only after the user reviews full snapshot contents (including provider credentials/history). Preparation decides create/unlock/restore/ready; never create over an existing vault. Revision and preview proofs are server/Core-issued, never synthetic. The legacy metadata route cannot accept full-snapshot consent.

GitHub OAuth now survives process restart in the private `native-account.enc.json` v2 Keystore envelope, with independent `openless-native-account\\0v1\\0github.oauth_token\\0` AAD and a version-1 bound record. It is not a provider sync document. Explicit logout removes only that local envelope (and its pending/temp siblings), including when provider recovery is fenced; it never resets the Keystore key. Unrecognized/corrupt data cannot be overwritten during login.

`credentials/sync.rs` captures one coherent provider image, projects only Core's allowed accounts, and restores under the exact bound exclusive permit. The blocking worker retains that permit through cancellation. OAuth, custom server tokens, local wrapping keys and unrelated root fields are not exported or overwritten. Core owns restore journaling/generation/recovery; host restore does not acquire an ordinary mutation permit beneath the exclusive lease.

App-owned wrapping/remembered keys use the existing `sync-secrets/<account>.json` encrypted v2 envelope and account-bound `openless-e2ee-local-keystore\\0v1\\0` AAD. Records remain version 1, 32-byte base64url keys. They use the shared Java Keystore crypto without changing its provider migration marker or deleting its master key. Reads and writes serialize on the vault operation lock; differing existing key bindings are not replaced. Passwords and keys never cross status/error IPC. Kotlin intentionally uses `rememberKey=false`, clears password fields on dismissal, and disables saved state/autofill for them.

The account screen re-reads status after each mutation, on explicit navigation-bar refresh and while attached (silent 5-second reads). Failed/unknown writes are not automatically replayed. Restore presents real counts and explicit per-conflict choices (default keep local), then applies the exact preview once. Device-only settings are listed for review. Local Rust tests use fake crypto only at the Java boundary; Robolectric tests use a fake gateway and do not prove production-server authorization.

## Events

Actual receiver implemented by Kotlin parent:

```kotlin
com.openless.app.mainui.core.NativeCoreEvents
@JvmStatic fun onCoreEvent(kind: String, payloadJson: String)
```

- `backend:event`: unmodified serialized Core BackendEvent (session identity included).
- `backend:resync`: real `BackendSnapshot` after event-channel lag.
- Existing `OpenLessOverlayBridge.onCapsuleStateChangedWithSession(String,String,float,String)` and `onImeSessionEvent(String)` remain callback paths. Old command failures return/throw `Unsupported`, including an IME request/session-bound error event when applicable.
- Native callbacks occur on a runtime thread; Kotlin must post to main and use independent observers, not steal `OverlayBridge.listener`/`imeListener` slots.

## Native settings permission diagnostics

The Kotlin native settings screen reports current IME, microphone, notification, battery-optimization, accessibility, Shizuku, and overlay states from Android APIs/bridges. Tapping a card only opens the corresponding system settings or an explicit Shizuku action; it never grants permissions, switches the default IME, starts the overlay, or installs a device package. These diagnostics are informational and do not change the host's `readyForDistribution` gate.

## Persistent identity / vault boundary

- Core data stays `Context.filesDir/OpenLess` and Core cache stays its `cache/` child. No hardcoded `/data/user/0/...`, `/data/local/tmp`, or new storage root.
- Existing Core repositories (preferences/history/activity/vocabulary/styles) retain Core formats. The crate does not edit the app workspace or lockfile.
- Provider metadata and secret mutations use existing `credentials.enc.json` format `openless-android-credentials`, envelope version 2/account `credentials.v1`, with exact existing AAD `openless-android-credentials\0` + `2\0` + `com.openless.app\0` + `credentials.v1`. Known root/field types are validated; unknown JSON root and per-channel fields are preserved rather than replaced by a new schema.
- AES/Keystore operations delegate to existing Kotlin `OpenLessCredentialVault.open/seal([B,[B):[B` and `markMigrationComplete():[B`; aliases v3/v2 and existing software fallback remain owned by that unchanged Kotlin adapter. JNI status byte 0 means success. Any other response fails closed; there is no Rust plaintext fallback or deleteKey/reset call.
- Writes require Core's exact bound `SyncWriteGate`. The ordinary mutation permit is acquired BEFORE the vault storage mutex. Seal/open verification precedes private `0600` temporary persistence; fsync and reread verification precede promotion to `.json.pending`; the migration marker precedes atomic rename to main and parent fsync. A failed attempt before durable authority changes preserves old bytes and aborts unmodified; an uncertain post-pending/marker/rename failure retains recovery evidence and leaves Core's write gate fenced. It never returns fabricated success or erases a verified candidate to simulate rollback.
- Reads may inspect a valid v2 `.json.pending` candidate without mutating it. Promotion is permitted only under an admitted ordinary mutation, after both candidate and existing main image validate; an unknown newer main image cannot be overwritten. A global incomplete-mutation/restore journal remains fenced: this port does not bypass it or claim full secure-restore recovery is available.
- Core `CredentialDirectory` owns metadata policy and revision CAS. An additional owned mutation lease spans complete Directory load/has-secrets/save and all secret writes/removals; the blocking worker keeps it even if the async caller is cancelled. This prevents blank-channel cleanup from erasing a concurrent successful secret write. Reads stay independent, and no credential operation holds `preferences_command_gate` while waiting for Java/Vault.
- `get_credentials` is now real Core `CredentialsStatus` built with shared provider rules (including actual providerType and multifield auth), not a network test. An unported local ASR runtime is not marked ready. Startup's `backend.credentials` is Core's cached boot status; a locked/unsupported vault must be presented from the separate failing `get_credentials` command, not treated as empty just because Core boot uses a fallback status.
- UI credential writes require an explicit provider/channel editor identity. `read_credential` is never exposed. Unsupported account/namespace, malformed known fields, protocol/header/temperature violations, legacy/plaintext, legacy recovery, non-empty legacy Marketplace state and unsupported versions fail without clearing the vault. New/written SIWC auth and mutations targeting existing SIWC channels remain unsupported rather than skipping authorization cleanup.
- SIWC, legacy migration and local migration bundle UI remain unported. E2EE provider capture/restore and app-owned sync secrets are implemented as described above. Channel CRUD follows Core's normal metadata ordering/selection policy, but it does not pretend a local runtime was loaded or write a full Core preferences document. Explicit activation remains a rejected command until runtime ownership and any preference effects can be coordinated safely without holding the preferences snapshot gate across Java calls.

## Port matrix / do not ship until completed

| Port | First slice | Required next work |
|---|---|---|
| Tokio / process Core / repositories | implemented and actual Android target compiled | lifecycle/device verification |
| Core event pipe | implemented, no AppHandle | subscriber/device tests and native UI lifecycle |
| preference/vocabulary writes | real Core CAS/CRUD, bounded allowlist | remaining runtime side effects before opening more fields |
| existing v2 vault | real status/read/write/remove + Core Directory CRUD/test metadata, exact AAD/Kotlin Vault, verified persistence/Core write gate | explicit activation/runtime effects, legacy migration, SIWC and full secure restore remain rejected; fixture-tested, not device-vault acceptance |
| Recorder / PCM / archives | real AudioRecord/DSP/archive and CaptureHost use exact unopened/typed release/quarantine callbacks; main-app recording capability is enabled separately from distribution readiness, and native IME uses its scoped producer seam | complete overlay entry/ack/result delivery; device/OEM/provider validation remains |
| local Sherpa / model store / provider routing | arm64 Android advertises local ASR; native commands route download, cancellation, cleanup, delete and activation through Core. Download status projects Core events, and the UI uses the same store/runtime as credential status and capture. Omni activation uses the encrypted-vault provider selection; explicit remote model discovery is distinct from presets. | real network/model download, native recognition and device behavior still require device validation |
| IME voice and overlay recording | native IME producer routes explicit actions through actual mic promotion and scoped Core binding/finish/cloud/cancel; legacy Application keeps original JNI fallback; **overlay recording still Unsupported** | actual device/IME validation and overlay producer, external insertion, Undecided output target and terminal gestures |
| Overlay service show/hide/layout/settings effects | **diagnostics only; unported / capability false** | real JNI Service actions and preference transition effects; Kotlin overlay source must not be deleted |
| Accessibility/Shizuku/clipboard text insertion | **diagnostics only; insertion unported** | retain ordered fallback, truthful result and target binding; device insertion validation remains |
| Voice-edit from overlay / main Activity routing | **unported / capability false** | keep captured-session ownership and native route Intent; no hidden WebView |
| secure restore / local migration / marketplace | **unported** | preserve exact Core/Kotlin portable state and transactional fences |
| updater/signature/file services | **unported** | native Activity/SAF/installer adapters, existing signing policy |

No `Coordinator`, `AppHandle`, Tao, Wry, Tauri shim or React bundle is linked by this crate. Old web-window JNI exists only as an exception-producing compatibility endpoint telling callers to use native Activity routing. Other unavailable legacy JNI methods are explicit errors, not stub success; observation methods return genuine inactive/zero because this slice never arms observation.

## Build isolation

Use shared download cache but a separate target directory, for example:

```bash
CARGO_HOME=/data-win/openless-cache/cargo \
CARGO_TARGET_DIR=/data-win/openless-cache/agent/scratch/android-native-main-host-target \
CC_aarch64_linux_android=<NDK>/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android24-clang \
AR_aarch64_linux_android=<NDK>/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ar \
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=<same-clang> \
cargo build --locked --offline --manifest-path openless-all/android/rust/Cargo.toml --target aarch64-linux-android
```

This document does not claim APK installation, actual microphone/overlay behavior, user-vault migration or full Android feature parity has passed. First-slice tests use temporary fixture roots and mock vault responses, never user credentials or devices.
