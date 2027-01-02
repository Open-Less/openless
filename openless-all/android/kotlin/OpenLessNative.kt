package com.openless.app

/** JNI bridge from Kotlin overlay / lifecycle code into Rust Coordinator. */
object OpenLessNative {
    private const val BACKEND_CONTRACT_VERSION = "2.0.0"

    init {
        try {
            System.loadLibrary("openless_lib")
        } catch (error: UnsatisfiedLinkError) {
            android.util.Log.e("OpenLessNative", "failed to load openless_lib", error)
        }
    }

    /** Standalone native host bootstrap; must run off the UI thread. */
    @JvmStatic external fun nativeInitialize(context: android.content.Context): String

    /** Core command envelope (ok/value/error); must run off the UI thread. */
    @JvmStatic external fun nativeInvoke(command: String, argsJson: String): String

    /** Isolated native LAN microphone sender. Worker thread only; never runs local ASR. */
    @JvmStatic external fun nativeRemoteMicrophoneCall(argsJson: String): String

    /** Opt-in isolated IME actor; never used by the legacy IME path. Worker thread only. */
    @JvmStatic external fun nativeImeActorCreate(configJson: String): String
    @JvmStatic external fun nativeImeActorDispatchJson(handle: String, frame: String): String
    @JvmStatic external fun nativeImeActorDestroy(handle: String): String
    /** Trusted live editor owner only: state/readback + one-shot grant mailbox. */
    @JvmStatic external fun nativeImeActorLiveCall(operation: String, handle: String, payload: String): String

    @JvmStatic external fun nativeStartDictation()

    @JvmStatic external fun nativeStartDictationWithTranslation(translation: Boolean)

    @JvmStatic external fun nativeStopDictation()

    @JvmStatic external fun nativeStopDictationWithTranslation(translation: Boolean)

    @JvmStatic external fun nativeStopDictationAsQuickNote()

    @JvmStatic external fun nativeCancelDictation()
    @JvmStatic external fun nativeObserveVocabularyText(generation: Long, text: String): Boolean
    @JvmStatic external fun nativeVocabularyObservationActive(generation: Long): Boolean
    @JvmStatic external fun nativeVocabularyObservationRemainingMs(generation: Long): Long
    @JvmStatic external fun nativeCurrentVocabularyObservation(): Long
    @JvmStatic external fun nativeStopVocabularyObservation(generation: Long)
    @JvmStatic external fun nativePendingVocabularySuggestions(): String
    @JvmStatic external fun nativeResolveVocabularySuggestion(id: String, accept: Boolean): Boolean
    @JvmStatic external fun nativeAddLearnedVocabulary(phrase: String): Boolean

    @JvmStatic external fun nativeAddVocabularyWord(phrase: String)

    @JvmStatic external fun nativeAddCorrectionRule(pattern: String, replacement: String)

    @JvmStatic external fun nativeCorrectionRulePatterns(): String

    @JvmStatic external fun nativeRemoveCorrectionRule(pattern: String)

    @JvmStatic external fun nativeVocabularyPhrases(): String

    @JvmStatic external fun nativeRemoveVocabularyWord(phrase: String)

    /** Registers [context] as the active JNI Context for Rust->Kotlin callbacks. */
    @JvmStatic external fun nativeRegisterActivityContext(context: android.content.Context)

    @JvmStatic external fun nativeUnregisterActivityContext(context: android.content.Context)

    /** Returns true when a Context is currently registered via nativeRegisterActivityContext. */
    @JvmStatic external fun nativeHasRegisteredActivityContext(): Boolean

    @JvmStatic external fun nativeBackendSnapshot(): String

    /** "local", "cloud" or "unavailable" — which recognizer the next dictation uses. Blocks on a credential read: call off the main thread. */
    @JvmStatic external fun nativeAsrRoute(): String?
    /** "<local>,<cloud>,<latest>" dictation counts from history; latest is "local", "cloud" or empty. Reads history: call off the main thread. */
    @JvmStatic external fun nativeAsrUsage(): String?
    @JvmStatic external fun nativeImeCommand(json: String): String
    @JvmStatic external fun nativeCloudPinyin(pinyin: String): String
    @JvmStatic external fun nativePublicDictionary(base: String, action: String): String

    @JvmStatic
    fun requireBackendContract() {
        val response = org.json.JSONObject(nativeBackendSnapshot())
        val version = response.optString("contractVersion")
        check(version == BACKEND_CONTRACT_VERSION) {
            "unsupported backend contract version: $version"
        }
        check(response.optBoolean("ok")) {
            response.optString("error", "backend unavailable")
        }
    }

    @JvmStatic external fun nativeSwitchStylePack()

    @JvmStatic external fun nativeFinalizeVoiceEditFromOverlay()

    @JvmStatic external fun nativeNotifyOverlayDestroyed()

    /** Idempotently recreates the "main" WebviewWindow on the latest Tao Activity if missing. */
    @JvmStatic external fun nativeEnsureMainWebviewWindow(): Boolean

    @JvmStatic external fun nativeExportProviderSettings(includeCredentials: Boolean): String
    @JvmStatic external fun nativeImportProviderSettings(json: String, selection: Boolean, credentials: Boolean): String

    /** Versioned, bounded local migration bundle facade. Payloads are base64 only at the JNI boundary. */
    @JvmStatic external fun nativeExportLocalMigrationBundle(
        mode: String,
        includeCredentials: Boolean,
        password: String,
    ): String

    @JvmStatic external fun nativeInspectLocalMigrationBundle(bundleBase64: String): String
    @JvmStatic external fun nativePreviewLocalMigrationBundle(
        bundleBase64: String,
        password: String,
        mode: String,
    ): String

    @JvmStatic external fun nativeImportLocalMigrationBundle(
        bundleBase64: String,
        password: String,
        mode: String,
        choicesJson: String,
        expectedGeneration: String,
        expectedAndroidRevision: String,
    ): String
}
