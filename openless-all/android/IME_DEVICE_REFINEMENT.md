# PR #1513 — device-driven IME refinement

## Delivered behavior (15 acceptance areas)

1. The upper-left button draws the installed OpenLess application icon, not the former green nine-dot grid or a stretched wordmark.
2. The expanded menu is independent of toolbar preferences and contains exactly: 语音转文字、表情、键盘选择、定制工具栏、剪切板、手写找字、翻译、繁体输入、润色、悬浮键盘、单手模式.
3. Menu entries dispatch to native panels/actions. Emoji works on the legacy writer as well as the actor. Chinese/English/stroke selection is explicit. Handwriting, translation, AI and traditional input request their actual actor capability instead of silently redirecting to settings. Private/unverifiable editors and pending drafts still fail closed. Cloud AI requires a configured provider and an explicit generation confirmation; generated text is previewed before insertion/replacement.
4. The logo becomes a downward chevron for open tools, emoji, candidate expansion and local/studio panels; it closes the panel. Clipboard/voice/stroke surfaces use the same header to return to typing. The redundant bottom tools/emoji/history return controls are removed from the embedded keyboard.
5. The lower-right system-input-method shortcut is removed. The system picker remains an explicit keyboard-selection menu entry.
6. Toolbar visibility and order are editable inside the keyboard and apply immediately; overflow is horizontally scrollable. These preferences no longer alter the fixed eleven-item menu. Toolbar icons retain full alpha and normal foreground contrast.
7. Keyboard settings expose three core sections (schemes/dictionaries, appearance/layout, feedback/gestures). Language switching stays on the keyboard and in keyboard selection, not in a settings default-language picker.
8. Nested Rime assets are staged recursively and atomically, and stale microphone-service launches satisfy the Android foreground deadline before gateway admission checks. See root causes below.
9. Idle speech instructions/status no longer force a second candidate row; redundant return labels are removed. Actual voice errors remain on the voice surface/accessibility path.
10. Keyboard selection / floating / one-handed controls expose height (220–420 dp), bottom raise (0–120 dp), floating horizontal/vertical position and reset. Form/position preferences persist outside the experimental writer.
11. The toolbar voice capsule now has a real hold/release/cancel path in Chinese and English. Voice handoff preserves the initiating pointer rather than cancelling it during actor presentation teardown.
12. Pinyin letters are lowercase, including when an English auto-capital/Shift state survives a language transition. English capitalization is unchanged.
13. Candidate/preedit/prediction content occupies the existing top slot, with the logo still accessible; it does not add height below the toolbar. Idle restores the configured toolbar.
14. Delete repeat survives candidate/editor relayout. QWERTY and T9 support repeat, upward clear, and stepped leftward deletion; the legacy writer previews a selection and commits deletion on release, with cancellation/retraction restoring a collapsed cursor. Partial/unverifiable extracted documents are never treated as the whole field.
15. Space-key horizontal movement retains pointer ownership and moves the cursor in both directions; multi-step deltas are honored by the legacy editor writer.

## Root causes and evidence

- The initial `adb -s 192.168.1.24:5555 logcat -d` capture contains two `com.openless.app` fatal exceptions (18:42:11 and 18:42:16): `RemoteServiceException: Context.startForegroundService() did not then call Service.startForeground()` for `MicrophoneCaptureService`. Previously, missing/retired/busy gateway admission could exit before platform foreground promotion. Platform notification promotion now happens first; it does **not** authorize recording. Permission checks, gateway claim, observation, and typed admission still gate capture. Rejected requests remove the notification and stop.
- `AssetManager.list("rime")` returns both files and directories. The old flat copy loop attempted `assets.open("rime/en_dicts")`. The existing device profile was incomplete, ending after `en.tsv`, without `en_dicts`. The copier now traverses directories, resumes a partial copy, publishes leaves atomically and puts the version marker last.
- A pre-existing prebuilt stamp could match the bundle version even though the repaired dictionary sources were newer. That made Rime rebuild a large dictionary on-device. The seed identity now includes the actual staged source-tree mtime so repaired assets reseed bundled tables rather than forcing startup compilation.
- Candidate visibility previously changed grid geometry; `KeyGrid.onLayout()` cancelled every active pointer. This interrupted repeat/voice/cursor sessions. Candidate content now shares the existing top slot and harmless relayout no longer revokes pointer ownership. Size/mode/detach/cancel boundaries still cancel interactions.
- Legacy emoji insertion, swipe clear and stepped deletion were missing or actor-only despite the actor default being off. They now have guarded legacy editor implementations.

## Verification and build boundaries

Host command (with a full JDK, SDK and the existing debug key):

```sh
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
./gradlew :app:test :app:compileReleaseKotlin :app:assembleDebug :app:assembleDebugAndroidTest \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/ime-device-refinement/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

`CARGO_TARGET_DIR` is not overridden. No Rust/C++ source is changed: native libraries and Rime assets are staged from the previously installed APK. The APK uses the existing installation's debug signing key; no application-data uninstall is necessary. This is an explicit **local debug acceptance** APK, not a distribution-ready release: native host metadata continues to report `readyForDistribution=false`.

New regressions cover the eleven-item menu, arrow dismissal, immediate toolbar customization, fixed-height candidate slot, lowercase Pinyin, repeat through candidate relayout, delete/cursor gestures, Chinese toolbar hold/release/cancel, recursive interrupted-asset recovery, prebuilt stamp invalidation, and foreground promotion before rejected gateway claims. Device instrumentation additionally checks the actual packaged Rime decoder and survival beyond the OS foreground deadline for a retired request, without writing into a host application's editor.

Debug and Release Kotlin compilation, Debug APK assembly and Android-test APK assembly all pass. Host unit results: **835 discovered, 777 passed, 58 skipped, zero failures/errors** (`:app:test`). The six new legacy-editor regressions also cover supplementary Unicode, focus changes and external document changes during a held deletion: gestures cannot split a surrogate pair, and late releases cannot delete text or collapse a selection in a newer editor.

Device results: the two `ImeDeviceCrashRegressionTest` checks pass, as do the three selected `RimeEngineIntegrationTest` cases (candidate deletion/commit acknowledgement, expanded candidate order, ranged candidate/Space selection): **5 passed**. Post-test logcat has no new OpenLess fatal exception; the two old foreground-service crashes remain in the historical buffer. APK installation uses `adb -s 192.168.1.24:5555 install -r` and preserves application data.

The device remains password-locked. Consequently, visual keyboard interaction and real spoken-audio/ASR/provider end-to-end acceptance are **not completed**. Provider/network recognition is not implied by successful builds, gesture callback tests or a native decoder test. This is a follow-up acceptance requirement, not a claim that every requested real-device scenario has passed.
