# OpenLess Android Technology Standard

**Canonical publication path:** `docs/architecture/android-technology-standard.md`
**Status:** Accepted technology decision; publication draft
**Audience:** OpenLess human developers, reviewers, and coding Agents
**Applies to:** The OpenLess Android application, Android-facing shared code, and any change that crosses the Android UI, native-platform, core, or migration boundaries.

> This document is the authoritative architecture standard once published at the canonical path above. The draft file is a review artifact; it is not a second standard. Do not maintain divergent copies.

## 1. Decision and scope

OpenLess Android UI is **Kotlin + Jetpack Compose + an OpenLess-owned design system**. Android UI is platform-native. iOS UI remains platform-native as well; Android and iOS may share contracts and semantics, but they do not share UI implementation code.

Compose Cupertino is optional. If used, it is an implementation detail behind a replaceable OpenLess-owned adapter. It is never the product foundation, never the feature-level UI API, and never a reason to move Android platform capabilities out of native Android code.

Kotlin/Rust/native Android own the platform boundary for:

- IME integration;
- `AccessibilityService` integration;
- overlays and windows outside the ordinary Compose hierarchy;
- microphone capture and audio permission flows;
- runtime permissions and capability checks;
- lifecycle, process, configuration, and service integration;
- settings intents and other Android intents;
- background and foreground work; and
- JNI/FFI entry points and their ownership, threading, and error handling.

Shared layers may contain Rust/core protocols, typed state and commands, semantic design tokens, and error/capability contracts. Shared layers do not become a shared UI layer. Android and iOS render their own native UI from those contracts.

This standard governs new work and changes to existing work. It does **not** authorize a silent rewrite of existing standalone Kotlin Views/native work, WebView/Tauri paths, or any other established surface. Any conversion, replacement, or consolidation is a separately named migration with its own scope, inventory, review, verification, rollout, and rollback plan.

### 1.1 Normative language

- **MUST** and **MUST NOT** are hard requirements.
- **SHOULD** and **SHOULD NOT** are defaults that require a documented reason to deviate.
- **MAY** is permitted only when it remains within the ownership and dependency boundaries in this document.
- A review comment, local preference, wireframe, or library default does not override a MUST rule. Change control or an explicitly approved, time-bounded exception is required.

### 1.2 Non-goals

This standard does not prescribe:

- product-specific screen copy, branding, or visual specifications;
- the internal algorithm used by the Rust/core layer;
- an iOS UI framework;
- a migration schedule for legacy surfaces; or
- a particular Compose Cupertino library or version.

It does prescribe where those decisions may live and how they must be isolated.

## 2. Hard rules

1. **Use the selected stack for new Android UI.** New product UI and materially new Android screens MUST be implemented in Kotlin and Jetpack Compose through OpenLess-owned design-system APIs.
2. **Keep the design system OpenLess-owned.** Feature code consumes OpenLess components, semantic tokens, and contracts. A third-party design system MAY be an implementation dependency of the OpenLess design system, but MUST NOT become the product-facing API.
3. **Isolate optional Cupertino support.** Compose Cupertino MAY be used only behind a replaceable adapter owned by the OpenLess design-system layer. Feature modules MUST NOT import, construct, theme, or expose Compose Cupertino types directly.
4. **Keep Android capabilities native.** IME, `AccessibilityService`, overlays, microphone, permissions, lifecycle, settings intents, background work, and JNI/FFI MUST remain behind Kotlin/Rust/native Android platform adapters. A composable renders state and emits an intent; it does not own the capability.
5. **Share contracts, not platform UI.** Rust/core protocols, typed state/commands, semantic design tokens, and error/capability contracts MAY be shared. Android and iOS UI source, Compose types, Android framework objects, and platform lifecycle objects MUST NOT be shared across platforms.
6. **Make boundaries visible.** Cross-layer calls MUST use typed state, commands, events, errors, and capability results. Do not pass `Activity`, `Context`, `View`, `Composable`, `CoroutineScope`, `AccessibilityNodeInfo`, or other platform/UI objects through shared domain contracts.
7. **Preserve existing surfaces by default.** Existing standalone Kotlin Views/native work and WebView/Tauri paths MUST remain identifiable and independently reviewable. Do not silently conflate them with Compose or replace them as incidental cleanup.
8. **Make migrations explicit.** A conversion, replacement, or consolidation of an existing surface MUST be a separate migration proposal or explicitly separate migration change with an inventory, reason, boundaries, acceptance criteria, rollout/rollback plan, and owner.
9. **Keep secrets out.** Source, design-system code, documentation, issue bodies, logs, test fixtures, and examples MUST NOT contain credentials, tokens, private keys, or copied sensitive user data.
10. **Do not bypass the standard by changing the label.** Calling a feature a prototype, bridge, preview, or temporary screen does not relax these rules if it ships in or changes the Android product.

## 3. Layer ownership

The following ownership map is normative. When a concern appears to cross layers, keep the owner at the narrowest native boundary and expose a typed contract to the caller.

| Layer | Owns | May depend on | Must not own or expose |
|---|---|---|---|
| **Android feature UI** | Screen composition, UI state rendering, user intent collection, navigation presentation, feature-specific content | OpenLess design-system APIs, typed state/commands/events, lifecycle-aware collection APIs | Direct Cupertino APIs, raw capability plumbing, service registration, FFI details, secrets |
| **OpenLess design system** | Semantic tokens, components, modifiers, themes, states, semantics, focus behavior, platform-size adaptation, visual tests | Jetpack Compose; optional isolated implementation adapters; platform-neutral semantic contracts | Product business rules, permissions, microphone/IME/accessibility services, background work, direct feature dependency on third-party UI libraries |
| **Compose/Cupertino adapter** | Mapping an optional dependency to OpenLess component behavior and tokens; replacement boundary | OpenLess design-system interfaces and the isolated optional dependency | Product-facing APIs, feature state, native capability ownership, mandatory dependency for all UI |
| **Android native/platform adapter** | Activities, services, receivers, IME, `AccessibilityService`, overlays, microphone, permissions, lifecycle, settings intents, background/foreground work, persistence integration, platform error mapping | Android SDK, lifecycle/work APIs, typed core contracts, explicit JNI/FFI boundary | Design-system styling, feature composable trees, hidden side effects in rendering |
| **Rust/core/domain** | Core protocols, domain logic, validation, durable/shared state where appropriate, typed commands/events/errors/capability contracts | Platform-neutral Rust dependencies and explicit FFI contract definitions | Compose, Android framework objects, `Context`, `Activity`, UI lifecycle, platform permission prompts |
| **JNI/FFI boundary** | Explicit translation between native Android/Kotlin and Rust/core types; ownership, cancellation, threading, error propagation, version compatibility | Generated or reviewed bindings and typed contracts | Ad hoc callbacks from composables, leaked pointers/handles, unbounded blocking, platform UI decisions |
| **Existing Kotlin Views/native surface** | Its current view/controller implementation and behavior while it remains in service | Its documented existing contracts and platform adapters | Silent conversion to Compose, undocumented shared ownership with a new Compose screen |
| **WebView/Tauri surface** | Its current web/runtime boundary while it remains in service | Its documented bridge and platform host | Silent replacement with Compose, or use as an escape hatch from native capability rules |
| **iOS UI** | Native iOS presentation and interaction implementation | Shared semantic contracts, typed protocol concepts, platform-neutral tokens where useful | Android Compose code, Android framework objects, a shared cross-platform UI implementation |

### 3.1 Required direction of data flow

The default Android flow is:

```text
user action
  -> Compose UI
  -> typed command / intent
  -> Android native adapter and/or Rust/core
  -> typed state / event / error / capability result
  -> lifecycle-aware state collection
  -> Compose UI
```

A UI component MAY invoke a feature-level callback or command interface. It MUST NOT reach through that callback to perform permission requests, register services, start background work, call JNI directly, or inspect platform internals. The feature/platform layer performs the operation and returns an observable result.

## 4. Compose and dependency policy

### 4.1 Jetpack Compose

Jetpack Compose is the Android UI implementation technology for new product UI. Compose runtime, UI, foundation, and the approved OpenLess design-system implementation are normal Android UI dependencies. Feature modules should depend on the smallest stable OpenLess API surface rather than on implementation modules.

Compose code MUST:

- keep rendering a function of observable state;
- hoist state to the lowest owner that must coordinate it;
- emit typed user intents rather than embedding capability work in rendering; and
- use lifecycle-aware collection and cancellation.

### 4.2 Compose Cupertino

Compose Cupertino is an optional dependency, not a baseline requirement. Its use is valid only when all of the following hold:

- the dependency is declared in the isolated adapter/design-system implementation module;
- the adapter maps it to OpenLess-owned components, semantic tokens, states, and semantics;
- feature modules import only OpenLess APIs and do not leak Cupertino types in public or shared contracts;
- removal or replacement of the dependency does not require feature-level rewrites; and
- tests cover the OpenLess behavior and accessibility contract rather than only the third-party implementation.

The adapter MUST be replaceable. It MUST NOT define the product's information architecture, capability model, state model, or cross-platform contract. Do not introduce Compose Cupertino merely to imitate an iOS surface when a platform-native Android treatment is clearer or when it would make the dependency foundational.

A dependency graph or API review MUST reject any feature-to-Cupertino edge, any Cupertino type in a shared contract, and any requirement that every Android build include Cupertino. If the library cannot be isolated cleanly, do not add it.

### 4.3 Other UI dependencies

Any Material, component, icon, animation, or UI utility library that is not OpenLess-owned MUST be treated the same way: implementation detail behind the design-system boundary, or a separately reviewed exception. Third-party APIs MUST NOT be the feature's stable design vocabulary by accident.

Before adding a UI dependency, record its purpose, module boundary, licensing and maintenance check, binary/performance impact, accessibility behavior, replacement plan, and verification evidence. Prefer a small OpenLess adapter over dependency leakage.

## 5. OpenLess design-system boundaries

The design system is a product-owned semantic layer, not a bag of convenient widgets.

### 5.1 What it owns

The design system owns:

- semantic color roles and contrast variants;
- typography roles and font-scale behavior;
- spacing, sizing, shape, elevation, and motion tokens;
- icon and illustration slots with content descriptions where applicable;
- reusable components and their visual, interaction, loading, error, disabled, focused, and selected states;
- semantics, focus behavior, keyboard/switch interaction, and test hooks for those components;
- theme and window-size adaptation; and
- mapping to isolated implementation adapters.

Tokens MUST express meaning (`surface`, `contentPrimary`, `actionDestructive`, `focusIndicator`, and similar roles), not just raw values. Feature code SHOULD use semantic tokens and components. A feature MAY use a local value for layout intrinsic to its own content when no design-system token applies, but it MUST not recreate a design-system role or hide a product-wide visual decision in a screen.

### 5.2 What it does not own

The design system MUST NOT own:

- business rules or domain state transitions;
- permission prompts or capability checks;
- IME, accessibility-service, overlay, microphone, lifecycle, intent, service, or background-work registration;
- navigation-side effects that require an Android `Context` unless exposed through a typed feature callback;
- JNI/FFI calls;
- persistence or network operations; or
- platform-specific UI implementation shared between Android and iOS.

A component may expose a callback such as `onRequestPermission` only as a semantic user intent. The platform/feature owner decides whether, when, and how to act on it.

### 5.3 Extension rule

If a screen needs a component or state not provided by the design system, first decide whether it is a reusable semantic pattern. If it is reusable, add it to the design system with a documented API, token use, accessibility contract, previews/tests, and adapter behavior. If it is truly feature-specific, keep it local without importing third-party design-system APIs. Do not create a one-off copy of a global component.

## 6. Native capability, lifecycle, and background rules

### 6.1 Native capability ownership

The native platform boundary is the only owner of Android capabilities. In particular:

- **IME:** manage input connections, editor actions, focus integration, and IME lifecycle in native Android integration; Compose receives state and emits commands.
- **`AccessibilityService`:** implement service declaration, node/event handling, lifecycle, security-sensitive behavior, and capability status natively; the UI only presents status and requests typed actions.
- **Overlays:** create, update, and remove overlay windows through the native owner with explicit permission, visibility, and lifecycle tracking. A Compose overlay is not permission to bypass Android window rules.
- **Microphone:** perform capture, audio focus, privacy indication, permission, cancellation, and failure handling in native/platform code. Never open the microphone as a rendering side effect.
- **Permissions:** request and interpret permissions through an explicit native state machine. The UI renders the state and explains the user action; it does not assume a grant.
- **Lifecycle and settings intents:** launch settings or other intents through a platform adapter that owns the `Context`, result/cancellation behavior, and configuration/process transitions.
- **Background work:** schedule, cancel, retry, constrain, and observe background or foreground work through the native owner. UI scopes are not durable work owners.
- **JNI/FFI:** keep translation, ownership, cancellation, threading, and error mapping at the Kotlin/native-to-Rust boundary. Never hide an unbounded or blocking FFI call in a composable.

Rust/core MAY implement platform-neutral processing and protocols, and MAY be invoked by the native adapter through an explicit FFI contract. The Android adapter remains responsible for Android lifecycle and framework rules.

### 6.2 Lifecycle and state

- Collect state with lifecycle-aware APIs appropriate to the host lifecycle.
- Cancel screen-bound work when the screen/lifecycle leaves its active state.
- Do not start durable work from composition, `remember`, a preview, or a recomposition callback.
- Use state restoration only for restorable UI state; do not treat a saved UI bundle as the durable source of truth for core state.
- Handle configuration change, process death, service restart, permission denial, and loss of capability as explicit states where the feature requires them.
- Register listeners, callbacks, receivers, and service handles exactly once per owning lifecycle and release them on every exit path.
- Keep `Activity`, `Context`, `View`, service, and native handles out of long-lived shared state unless their ownership and release are explicit in the native layer.

### 6.3 Performance

The default is a responsive main thread and measured optimization:

- keep blocking I/O, serialization, database work, network work, and blocking FFI off the main thread;
- use stable, immutable UI models where practical and avoid unnecessary object churn in hot composition paths;
- provide stable keys for lazy collections and avoid doing unbounded work during composition;
- use `remember`, derived state, and memoization only for a demonstrated ownership or recomposition need, not as a substitute for measurement;
- avoid launching side effects from code that may run more than once; make effect keys and cancellation explicit;
- avoid polling when event/state observation is available;
- test large lists, font scaling, slow devices, cold start, permission transitions, service loss, and background/foreground transitions where the feature depends on them; and
- use the repository's real benchmarks, profiling tools, and CI tasks when available. Do not claim a performance gate passed without measured evidence.

A performance workaround MUST NOT move a native capability into a UI layer or make a third-party UI dependency foundational.

## 7. Accessibility and inclusive behavior

Accessibility is part of the component and feature contract, not a later visual pass.

Every new or changed screen/component MUST account for:

- meaningful semantics: role, label, value, state, action, and collection position where applicable;
- TalkBack and other screen-reader traversal, announcements, and focus restoration;
- keyboard, switch, and other non-touch interaction where the host supports it;
- platform-recommended touch target sizes and adequate spacing;
- text and non-text contrast, including focus and disabled states;
- dynamic font scaling without clipped or inaccessible content;
- RTL layout and localized strings, including expansion and pluralization;
- color-independent communication of status and errors;
- reduced-motion or motion-sensitive behavior where animation is used; and
- error, loading, empty, offline, denied, unavailable, and partial-capability states.

Do not “fix” accessibility by placing Android service logic in a composable or by importing a third-party component directly into a feature. Fix the design-system semantics or the native capability contract at the owner boundary.

## 8. Wireframe-to-implementation rules

A wireframe is a product intent and information hierarchy, not permission to choose an arbitrary implementation path. Convert it in this order:

1. **Identify the surface.** Classify the target as new Compose UI, an existing Kotlin View/native surface, a WebView/Tauri surface, or a separately approved migration. Preserve the existing classification unless the work is explicitly a migration.
2. **Build a screen/state map.** Record entry/exit, navigation/back behavior, content hierarchy, user actions, loading, success, empty, error, offline, denied, unavailable, and partial-capability states. Include configuration change, process death, and lifecycle implications when relevant.
3. **Map intent to ownership.** For each action, identify the typed command, the feature/core owner, the native capability owner, required permission/capability, cancellation behavior, and returned state/error. A wireframe action must not become a direct call from a composable to a platform API.
4. **Map visual meaning to OpenLess semantics.** Use design-system components and semantic tokens. If the wireframe requires a missing reusable pattern, extend the design system; do not import Cupertino or another third-party component directly into the feature.
5. **Respect Android conventions.** Preserve platform-native focus, back, IME, permission, settings, accessibility, window-size, and lifecycle behavior even when the wireframe resembles another platform.
6. **Specify responsive and inclusive behavior.** Define compact/expanded or other supported window behavior, font-scale behavior, RTL behavior, focus order, touch/keyboard/switch behavior, and reduced-motion behavior.
7. **Verify the result against the contract.** Check visual hierarchy, all state paths, semantics, capability transitions, lifecycle cancellation, performance, and the target surface's migration boundary. A screenshot that matches a wireframe is not sufficient acceptance.

If the wireframe cannot be mapped without replacing an existing surface or violating ownership, stop and request a separate migration or architecture decision.

## 9. Agent preflight: trigger and read timing

### 9.1 Trigger

An Agent MUST treat a task as **Android work** and invoke this standard when the task mentions or may change any of the following:

- Android UI, screens, navigation, Compose, Material, Cupertino, Kotlin Views, XML layouts, or WebView/Tauri Android hosting;
- Kotlin/Java Android modules, Gradle Android configuration, manifests, resources, themes, or UI dependencies;
- IME, `AccessibilityService`, overlays, microphone/audio capture, permissions, lifecycle, settings intents, notifications, services, receivers, WorkManager, foreground work, or background work;
- JNI, FFI, Rust Android bindings, core state/commands/events used by Android, or platform error/capability contracts;
- Android tests, previews, benchmarks, accessibility checks, or CI changes that alter these boundaries; or
- a wireframe, design request, refactor, dependency change, bug fix, or performance change that could touch an Android surface.

When uncertain whether a change is Android work, classify it as Android work until the boundary has been checked.

### 9.2 Read timing

The Agent MUST locate and read `docs/architecture/android-technology-standard.md` **after identifying the task and before opening, searching, editing, or testing Android source or selecting an implementation/dependency**. Reading repository metadata solely to locate the canonical document is allowed. The read is a preflight gate, not a final review step.

If the canonical document is missing, inaccessible, or inconsistent with the requested work, the Agent MUST stop before Android implementation and report the exact problem. It MUST NOT substitute memory, a stale copy, a similar document, or a third-party convention. During publication of this draft, an explicitly authorized documentation task may use this draft as the source artifact; Android implementation still waits for the canonical path to exist.

### 9.3 Required preflight record

Before implementation, the Agent MUST record in the task/PR notes, or in an equivalent reviewable location:

- that the canonical standard was read;
- the task's surface classification: new Compose, existing Kotlin View/native, WebView/Tauri, native capability, shared core/contract, or separate migration;
- the owning layer for each changed concern;
- whether Compose Cupertino or another third-party UI dependency is involved and where it is isolated;
- which verification gates apply; and
- any conflict, exception, or migration decision that requires approval.

The record may be brief, but it must be concrete enough for a reviewer to verify the boundary.

## 10. Prohibited actions

The following actions are prohibited unless first converted into an explicitly approved change to this standard or a separate migration/exception record:

- importing Compose Cupertino directly from a product feature or exposing its types in a public/shared contract;
- making Compose Cupertino, Material, WebView, Tauri, or another third-party UI technology the product foundation contrary to the selected stack;
- placing IME, `AccessibilityService`, overlays, microphone, permissions, lifecycle, settings intents, background work, or JNI/FFI ownership in composables, design-system components, or platform-neutral shared code;
- calling Android framework APIs, services, or JNI directly from a reusable design-system component or shared domain model;
- passing Android UI/framework objects through Rust/core or cross-platform contracts;
- sharing Android Compose/View UI implementation with iOS, or making iOS UI the template that Android must copy instead of using native conventions;
- silently converting, deleting, merging, or wrapping existing Kotlin Views/native, WebView, or Tauri work as part of unrelated feature work;
- introducing a migration without naming it, documenting its inventory and boundaries, and defining rollout/rollback and acceptance criteria;
- adding raw product-wide colors, typography, spacing, shapes, or interaction states in feature code when a semantic design-system boundary should own them;
- launching durable work, permission prompts, service registration, microphone capture, or unbounded work from composition or a UI-only scope;
- bypassing a missing capability, denied permission, lifecycle loss, or native error by showing a false success state;
- copying secrets or sensitive data into code, docs, issues, fixtures, logs, screenshots, or examples; and
- changing the standard opportunistically inside a feature implementation without the change-control record required below.

## 11. Stop conditions and violation handling

Stop before continuing implementation when any of these conditions is true:

1. The canonical standard was not read before Android work began, or it is missing/inaccessible.
2. The requested design requires a feature-level Cupertino dependency, a shared UI implementation, or a third-party dependency that cannot be isolated behind an OpenLess adapter.
3. The target surface cannot be classified as new Compose, existing native/View, WebView/Tauri, or an explicitly approved migration.
4. The proposed change would replace, conflate, or silently alter existing Kotlin Views/native or WebView/Tauri work.
5. A capability owner is unclear, or the proposal moves a listed native capability into Compose, the design system, or shared platform-neutral code.
6. A proposed shared type leaks Android/iOS UI or framework objects, or the FFI boundary lacks explicit ownership, cancellation, threading, or error behavior.
7. The wireframe or requirement has an unresolved state, permission, lifecycle, accessibility, or error path that changes architecture.
8. A dependency, permission, service, background task, or sensitive data path cannot be verified within the applicable gates.
9. A verification gate fails and the proposed workaround would hide, bypass, or redefine the failure.
10. The work would require an exception or a change to this standard but no approved record exists.

When a violation is found mid-task:

- stop making new changes at the violating boundary;
- preserve unrelated work and do not rewrite history to hide the violation;
- identify the exact file/module/dependency and the violated rule;
- separate any experimental code from the product path;
- ask for an explicit migration, exception, or standard change; and
- resume only after the relevant approval and verification plan are recorded.

A reviewer MUST reject “temporary” code that crosses a hard boundary without a bounded, approved exception. A failed gate is evidence to resolve, not permission to weaken the rule in the implementation.

## 12. Verification gates

Every Android change must pass the gates that apply to its classification. A gate may be omitted only when the task notes explain why it is not applicable.

### Gate 0 — Preflight and classification

- Canonical standard read at the required time.
- Surface and migration status recorded.
- Layer owners and dependency direction identified.
- No unresolved stop condition.

### Gate 1 — Architecture and dependency boundary

- New product UI uses Kotlin + Compose through OpenLess-owned APIs.
- Any Cupertino or other third-party UI dependency is isolated in a replaceable adapter.
- Feature modules do not expose or import isolated implementation types.
- Shared code contains only allowed contracts/core logic and no Android UI/framework objects.
- Native capability ownership remains in the Kotlin/Rust/native Android boundary.
- Existing View/native and WebView/Tauri surfaces are unchanged unless this is a named migration.

Verify with the repository's available module/API/dependency inspection, code review, and architecture tests. Do not treat a successful compile alone as proof of dependency isolation.

### Gate 2 — State, command, and lifecycle behavior

- UI renders observable typed state and emits typed intents/commands.
- Loading, success, empty, error, offline, denied, unavailable, and cancellation states are represented where applicable.
- Lifecycle cancellation, configuration change, process death, service loss, and permission transitions are handled where applicable.
- Durable/background work is owned by the native scheduler/service layer, not composition.
- JNI/FFI ownership, threading, cancellation, and error mapping are explicit.

Verify with unit, integration, lifecycle, and native-boundary tests appropriate to the changed concern.

### Gate 3 — Design-system and wireframe behavior

- Semantic tokens and OpenLess components are used.
- Reusable missing patterns were added to the design system rather than copied locally.
- The implementation covers the complete screen/state map, not only the happy-path wireframe.
- Existing surface classification and migration boundary are preserved.

Verify with previews, screenshot/UI tests, design review, or equivalent evidence. A screenshot comparison alone cannot satisfy the other gates.

### Gate 4 — Accessibility and platform behavior

- Semantics, roles, labels, values, actions, focus order, and announcements are correct.
- TalkBack/screen-reader, keyboard/switch, font scaling, contrast, RTL, localization, reduced motion, and touch-target behavior are checked as applicable.
- IME, back, settings, permissions, overlays, microphone, and service behavior follow Android platform ownership.

Verify with the repository's accessibility checks and device/emulator tests where possible; record manual checks when automation does not cover the behavior.

### Gate 5 — Performance and reliability

- No blocking main-thread I/O or unbounded FFI.
- Recomposition, lazy content, allocations, and side effects are appropriate for the measured use case.
- Cold start, large content, slow-device behavior, background/foreground transitions, and failure/retry behavior are checked when relevant.
- No leaked listeners, callbacks, service handles, windows, or native resources.

Use real profiling, benchmarks, leak checks, or targeted tests when the change affects performance or resource lifetime. Do not substitute an unmeasured assertion.

### Gate 6 — Review and delivery

- Relevant tests, lint, static checks, and CI tasks pass, or failures are explicitly recorded with an approved disposition.
- The diff contains no secrets or sensitive copied data.
- The PR/task notes include the preflight record, applicable gates, evidence, and any migration/exception link.
- Any standard change is handled through the change-control process below, not hidden in the feature diff.

No Android change is complete while an applicable gate or stop condition remains unresolved.

## 13. Change control

This standard is a durable architecture constraint. Change it deliberately:

1. Open a separate architecture change proposal or ADR; do not bury a standard change in a feature PR.
2. State the rule being changed, the motivation, alternatives considered, affected layers/modules, dependency and platform impact, legacy/migration impact, security/privacy implications, and rollback or reversion plan.
3. Include updates to design-system boundaries, Agent preflight instructions, prohibited actions, stop conditions, and verification gates when the change affects them.
4. Obtain review from the responsible OpenLess Android maintainers/architecture owners and record the decision.
5. Update the single canonical file at `docs/architecture/android-technology-standard.md`, then update any intentional pointers to it. Remove or clearly supersede stale drafts; do not create parallel standards.
6. Verify a representative Android implementation or dependency graph against the new rule before declaring the change effective.

### 13.1 Exceptions

An exception is not a silent waiver. It must be explicit, narrow, time-bounded, and reviewable, with:

- the exact rule and scope;
- owner and approving maintainer;
- reason and alternatives rejected;
- affected files/modules and dependency boundary;
- security, accessibility, performance, and lifecycle impact;
- tests and verification gates; and
- expiry, removal, or migration plan.

An exception does not authorize unrelated cleanup or a broader migration. If the exception becomes a recurring pattern, change the standard through the full process instead.

## 14. Android change checklist

Use this checklist in the task or PR description:

- [ ] I read `docs/architecture/android-technology-standard.md` before Android implementation.
- [ ] I classified the target surface and recorded whether this is a migration.
- [ ] New product UI uses Kotlin + Jetpack Compose through OpenLess-owned design-system APIs.
- [ ] Any optional third-party UI dependency is isolated behind a replaceable adapter; no feature/shared API leaks it.
- [ ] Native capability ownership is explicit for IME, `AccessibilityService`, overlays, microphone, permissions, lifecycle, settings intents, background work, and JNI/FFI as applicable.
- [ ] Shared code contains only permitted core/protocol/state/command/token/error/capability contracts.
- [ ] Existing Kotlin Views/native and WebView/Tauri paths were preserved unless a separate migration is approved.
- [ ] Wireframe states, errors, permissions, lifecycle, and responsive behavior are covered.
- [ ] Accessibility and performance checks are complete for the changed behavior.
- [ ] Applicable verification gates passed and evidence is linked or recorded.
- [ ] No secrets or sensitive data were added.
- [ ] Any exception or standard change has its required approval and expiry/rollout plan.

## 15. Summary rule

Build Android UI natively with Kotlin and Compose, let OpenLess own the design language, keep optional dependencies behind replaceable adapters, keep Android capabilities at the native boundary, share contracts rather than UI, preserve existing surfaces, and stop rather than silently crossing a boundary.
