package com.openless.app

import android.Manifest
import android.content.Context
import android.content.res.Configuration
import android.content.pm.PackageManager
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.icu.text.Transliterator
import android.inputmethodservice.InputMethodService
import android.os.Handler
import android.os.Looper
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.text.InputType
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

internal class ImeProducerCaptureBinding(private val bridge: OpenLessProducerCaptureBridge?) {
    companion object {
        private val generations = java.util.concurrent.atomic.AtomicLong(0)
    }
    val generation: Long = generations.incrementAndGet().also { check(it > 0) }
    private var targetEpoch = 0L
    private var owner: CaptureProducerOwner? = null
    private var active = false
    private var attached = false
    private var sensitive = true

    fun bindTarget(knownEditor: Boolean, attached: Boolean, sensitive: Boolean) {
        if (bridge == null) return
        revoke()
        check(targetEpoch < Long.MAX_VALUE)
        owner = CaptureProducerOwner(CaptureProducerSource.IME, generation, ++targetEpoch)
        update(false, knownEditor, attached, sensitive)
    }

    fun update(active: Boolean, knownEditor: Boolean, attached: Boolean, sensitive: Boolean) {
        val target = bridge ?: return
        if (owner == null) {
            check(targetEpoch < Long.MAX_VALUE)
            owner = CaptureProducerOwner(CaptureProducerSource.IME, generation, ++targetEpoch)
        }
        this.active = active
        this.attached = attached && knownEditor
        this.sensitive = sensitive || !knownEditor
        try {
            target.updateOwner(checkNotNull(owner), active, this.attached, this.sensitive)
        } catch (_: Throwable) {
            revoke()
        }
    }

    fun canCapture(): Boolean = owner != null && active && attached && !sensitive

    fun command(action: String, json: String, legacy: (String) -> String): String {
        val target = bridge ?: return legacy(json)
        val identity = owner ?: return "{\"ok\":false,\"error\":\"IME target is unavailable\"}"
        if (action != "cancel" && !canCapture()) {
            return "{\"ok\":false,\"error\":\"IME target is inactive or sensitive\"}"
        }
        return target.command(identity, json)
    }

    fun revoke() {
        val identity = owner
        owner = null
        active = false
        attached = false
        sensitive = true
        if (identity != null) runCatching { bridge?.revokeOwner(identity) }
    }
}

class OpenLessImeService : InputMethodService(), OpenLessOverlayBridge.OverlayStateListener {
    internal enum class InputMode { VOICE, STROKE, CLIPBOARD, ENGLISH }
    private enum class ShiftState { OFF, SHIFT_ONCE, CAPS_LOCK }
    private enum class EnglishLayer { LETTERS, NUMBERS, SYMBOLS }
    internal enum class LatinInputMode {
        ENGLISH,
        PINYIN;

        fun toggled(): LatinInputMode = if (this == ENGLISH) PINYIN else ENGLISH
    }

    private var lastCancelledImeRequest = 0L
    private var imeRequestId = 0L
    private var imeSessionId: String? = null
    private var typingVoiceOwner: ImeRequestOwner? = null
    private var activeImeOwner: ImeRequestOwner? = null
    private val imeFrameGate = ImeScopedFrameGate()
    private var externalVoiceSessionId: String? = null
    private var imeStopRequested = false
    private var imeCaptureEnded = false
    private var externalRecording = false
    private var externalProcessing = false
    private var microphoneGranted = false
    private var pendingCloudArm = false
    private var pendingImeStop = false
    private var cloudNoteDestination: Pair<String, String>? = null
    private val nativeProducerBridge: OpenLessProducerCaptureBridge?
        get() = (application as? OpenLessProducerCaptureOwner)?.producerCaptureBridge
    private val producerBinding by lazy { ImeProducerCaptureBinding(nativeProducerBridge) }
    private var producerViewActive = false

    private fun updateProducerTarget(attribute: EditorInfo?, newTarget: Boolean = false) {
        if (nativeProducerBridge == null) return
        val known = attribute != null && attribute.inputType != InputType.TYPE_NULL &&
            !attribute.packageName.isNullOrBlank()
        val attached = currentInputConnection != null
        val sensitive = !known || isSensitiveField(attribute) ||
            ImeLearningPolicy.isPassword(attribute?.inputType ?: InputType.TYPE_NULL)
        if (newTarget) producerBinding.bindTarget(known, attached, sensitive)
        else producerBinding.update(producerViewActive, known, attached, sensitive)
    }

    private fun revokeProducerTarget() {
        if (nativeProducerBridge == null) return
        producerViewActive = false
        producerBinding.revoke()
    }

    private fun sendImeCommand(action: String, cursorContext: AndroidCursorContext? = null): Boolean = try {
        val request = org.json.JSONObject().apply {
            put("action", action)
            put("requestId", imeRequestId)
            imeSessionId?.let { put("sessionId", it) }
            put("raw", rawModeArmed)
            put("quickNote", quickNoteArmed)
            put("cloud", cloudNoteArmed)
            if (action == "start" && cursorContext != null) {
                cursorContext.packageName?.let { put("frontApp", it) }
                put("cursorBefore", cursorContext.before)
                put("cursorAfter", cursorContext.after)
            }
        }
        val json = request.toString()
        val reply = if (nativeProducerBridge != null) {
            if (action != "cancel") updateProducerTarget(currentInputEditorInfo)
            producerBinding.command(action, json) { OpenLessNative.nativeImeCommand(it) }
        } else OpenLessNative.nativeImeCommand(json)
        val response = org.json.JSONObject(reply)
        check(response.optBoolean("ok")) { response.optString("error", "IME command failed") }
        true
    } catch (_: Throwable) {
        setState("error", ui("语音操作失败，请重试", "Voice operation failed; please retry"))
        false
    }

    private fun captureCursorContext(): AndroidCursorContext? {
        if (!OpenLessAndroidPreferences.cursorContextEnabled(this)) return null
        val started = android.os.SystemClock.elapsedRealtime()
        val editor = currentInputEditorInfo
        val connection = currentInputConnection
        val captured = if (editor == null || connection == null) null else ImePrivacyPolicy.captureCursorContext(
            enabled = true, inputType = editor.inputType, imeOptions = editor.imeOptions, packageName = editor.packageName,
            readBefore = { connection.getTextBeforeCursor(it, 0) }, readAfter = { connection.getTextAfterCursor(it, 0) })
        android.util.Log.i("OpenLessImeService", "cursor-context android status=${if (captured == null) "none" else "ok"} " +
            "source=input_connection before_chars=${captured?.before?.length ?: 0} after_chars=${captured?.after?.length ?: 0} " +
            "package=${editor?.packageName} elapsed_ms=${android.os.SystemClock.elapsedRealtime() - started}")
        return captured
    }

    private fun cancelImeSession() {
        if (imeRequestId != 0L) { lastCancelledImeRequest = imeRequestId; sendImeCommand("cancel") }
        imeRequestId = 0L
        imeSessionId = null
        typingVoiceOwner = null
        imeFrameGate.finish(activeImeOwner)
        activeImeOwner = null
        imeStopRequested = false
        imeCaptureEnded = false
        recording = false
        processing = false
        pendingImeStop = false
        cloudNoteDestination = null
        pendingCloudArm = false
        cloudNoteSubmitting = false
        renderVoiceUi()
    }

    private fun stopImeSession() {
        imeStopRequested = true
        imeCaptureEnded = true
        if (imeSessionId == null) pendingImeStop = true
        else if (!sendImeCommand("stop")) { recording = false; processing = false }
    }

    private fun onImeSessionEvent(json: String) {
        val event = runCatching { org.json.JSONObject(json) }.getOrNull() ?: return
        if (event.optLong("requestId") != imeRequestId || imeRequestId == 0L) {
            event.optString("sessionId").takeIf { it.isNotBlank() }?.let(imeFrameGate::retire)
            if (event.optLong("requestId") == lastCancelledImeRequest && event.optString("error") == "Persistence") {
                OpenLessNativeNotice.makeText(this, ui("录音清理失败，重新打开应用后重试", "Recording cleanup failed; reopen the app to retry"), Toast.LENGTH_LONG).show()
            }
            return
        }
        when (event.optString("kind")) {
            "started" -> {
                val identity = event.optString("sessionId")
                val owner = activeImeOwner
                if (owner == null || !owner.matches(sessionEpoch, imeRequestId)) {
                    if (identity.isNotBlank()) imeFrameGate.retire(identity)
                    return
                }
                if (imeSessionId == identity && imeFrameGate.isBound(owner, identity)) {
                    updateStatus(currentMessage)
                    return
                }
                val buffered = imeFrameGate.bind(owner, identity)
                if (!imeFrameGate.isBound(owner, identity)) {
                    cancelImeSession()
                    setState("error", ui("无法确认听写会话，请重试", "Could not identify the dictation session; retry"))
                    return
                }
                imeSessionId = identity
                if (!ImeVoiceFramePolicy.canApplyQueuedStartActions(buffered?.state)) {
                    pendingImeStop = false
                    pendingCloudArm = false
                    imeStopRequested = false
                    buffered?.let { onCapsuleStateChangedWithSession(it.state, it.message, it.level, it.sessionId) }
                    updateStatus(currentMessage)
                    return
                }
                if (pendingCloudArm) { pendingCloudArm = false; cloudNoteArmed = true }
                if (cloudNoteArmed && !sendImeCommand("cloud")) { cancelImeSession(); return }
                if (pendingImeStop) { pendingImeStop = false; stopImeSession() }
                buffered?.let { onCapsuleStateChangedWithSession(it.state, it.message, it.level, it.sessionId) }
                updateStatus(currentMessage)
            }
            "completed" -> {
                if (!ownsImeRequest() || event.optString("sessionId") != imeSessionId) return
                val destination = cloudNoteDestination
                val reviewCloudNote = cloudNoteReviewArmed
                typingVoiceOwner = null
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                imeStopRequested = false
                imeCaptureEnded = false
                imeSessionId = null
                recording = false
                processing = false
                cloudNoteArmed = false
                if (event.optBoolean("cloud")) {
                    if (reviewCloudNote) openCloudNoteDraft(event.optString("text"), destination)
                    else submitCloudNoteText(event.optString("text"), destination, imeRequestId)
                }
                else if (event.optBoolean("quickNote")) setState("done", ui("笔记已记录", "Note saved"))
                else commitImeText(event.optString("text"))
            }
            "error" -> {
                typingVoiceOwner = null
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                imeStopRequested = false
                imeCaptureEnded = false
                recording = false
                processing = false
                imeSessionId = null
                pendingImeStop = false
                pendingCloudArm = false
                if (event.optString("error") == "Cancelled") setState("cancelled", ui("已取消", "Cancelled"))
                else setState("error", ui("听写失败，请重试", "Dictation failed; please retry"))
            }
        }
    }

    private var sessionEpoch = 0L
    private var statusRevertToken = 0L
    internal var recording = false
    private var processing = false
    private var rawModeArmed = false
        set(value) {
            if (value) pendingCloudArm = false
            if (value && cloudNoteArmed) { cloudNoteArmed = false; if (cloudNoteArmed) return }
            field = value
            voiceButton?.rawModeActive = value
            status?.setTextColor(recordingAccentColor())
        }
    private var quickNoteArmed = false
        set(value) {
            if (value) pendingCloudArm = false
            if (value && cloudNoteArmed) { cloudNoteArmed = false; if (cloudNoteArmed) return }
            field = value
            voiceButton?.quickNoteActive = value
            status?.setTextColor(recordingAccentColor())
        }
    private var cloudNoteArmed = false
        set(value) {
            if (!value) {
                pendingCloudArm = false
                cloudNoteReviewArmed = false
            }
            if (value && imeRequestId != 0L && imeSessionId == null) {
                pendingCloudArm = true
                updateStatus(ui("正在准备云笔记", "Preparing cloud note"))
                return
            }
            if (field == value) return
            val previous = field
            field = value
            if (imeSessionId != null && !sendImeCommand("cloud")) { field = previous; return }
            if (value) {
                rawModeArmed = false
                quickNoteArmed = false
                val prefs = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
                cloudNoteDestination = (prefs.getString("key_cloud_note_webhook_url", "") ?: "").trim() to
                    (prefs.getString("key_cloud_note_webhook_token", "") ?: "").trim()
            }
            voiceButton?.cloudNoteActive = value || cloudNoteSubmitting
            status?.setTextColor(recordingAccentColor())
        }
    private var cloudNoteReviewArmed = false
    private var cloudNoteSubmitting = false

    private fun armedAccentColor(): Int? = when {
        rawModeArmed -> LINK_COLOR_RECORDING_RAW
        quickNoteArmed -> LINK_COLOR_QUICK_NOTE
        cloudNoteArmed || cloudNoteSubmitting -> LINK_COLOR_CLOUD_NOTE
        else -> null
    }

    private fun dictationInProgress(): Boolean = voiceUiState().editorLocked

    private fun recordingAccentColor(): Int =
        if (dictationInProgress()) armedAccentColor() ?: statusNormalColor else statusNormalColor
    internal var inputMode = InputMode.VOICE
    private var englishLayer = EnglishLayer.LETTERS
    private var latinInputMode = LatinInputMode.ENGLISH
    private val rimePinyinController by lazy { RimePinyinController(this) }
    private var pinyinComposingActive = false
    /** InputConnection owning the active pinyin composing span (null when none). */
    private var pinyinComposingConnection: android.view.inputmethod.InputConnection? = null
    private var quickChipPayload: String? = null
    private var quickChipLabel: String? = null
    private var quickChipExpiresAtMs: Long = 0L
    private var quickChipIsUndoDelete: Boolean = false
    private val englishComposingWord = StringBuilder()
    private var englishCandidateQueryEpoch = 0L
    private val englishCandidateProviderLazy = lazy { EnglishCandidateProvider(this) }
    private val englishCandidateProvider get() = englishCandidateProviderLazy.value
    internal var traditionalOutput = false
    private var clipboardSelectionMode = false
    private var clipboardSelectionAnchor = -1
    private var clipboardSelectionActive = -1
    private var clipboardHistoryMode = false
    private var clipboardHistoryCategory = OpenLessClipboardHistory.Category.ALL
    private var shiftState = ShiftState.OFF
    private var autoShift = false
    private data class EnglishEditAnchor(val connection: android.view.inputmethod.InputConnection, val offset: Int)
    private var englishAutoSpace: EnglishEditAnchor? = null
    private var lastEnglishSpace: EnglishEditAnchor? = null
    private var lastEnglishSpaceAt = 0L
    private var state = "idle"
    private var currentMessage = "点击开始说话"
    private var latestVoiceLevel = 0f
    private var status: TextView? = null
    private var voiceRawHint: TextView? = null
    private var statusNormalColor = Color.GRAY
    private var appliedKeyboardFootprintKey: String? = null
    private var surfaceHost: ImeSurfaceHost? = null
    private var keyboardSurface: View? = null
    private var draftBar: ImeDraftBar? = null
    private var voiceButton: ImeVoiceButton? = null
    private var voicePanel: ImeVoicePanel? = null
    private var voiceLinkWarning: TextView? = null
    private var backendLinkIndicator: View? = null
    private var keyboardHeader: ImeKeyboardHeader? = null
    private var asrRoute = "cloud"
    private var networkAvailable = true
    private val asrRouteRefreshing = java.util.concurrent.atomic.AtomicBoolean(false)
    private var backendLinkHealthy = true
    private val backendHeartbeatHandler = Handler(Looper.getMainLooper())
    private val backendHeartbeatRunnable = object : Runnable {
        override fun run() {
            runBackendHeartbeatCheck()
            backendHeartbeatHandler.postDelayed(this, BACKEND_HEARTBEAT_INTERVAL_MS)
        }
    }
    private var recordingStartedAtMs = 0L
    private var maxObservedLevelThisSession = 0f
    private var lastDictationText: String? = null
    private var lastDictationEpoch: Long = -1
    private var dictationTextUndone = false
    private var undoRedoButton: TextView? = null
    private var editResultButton: TextView? = null
    private var dictationResultRow: LinearLayout? = null
    private var englishUi = false
    private val simplifiedToTraditional by lazy { Transliterator.getInstance("Hans-Hant") }
    private val brandLogoBitmap: android.graphics.Bitmap? by lazy {
        try {
            assets.open("openless_wordmark.png").use { android.graphics.BitmapFactory.decodeStream(it) }
        } catch (error: Exception) {
            android.util.Log.w("OpenLessIme", "failed to load brand logo asset", error)
            null
        }
    }
    private val strokeController by lazy { StrokeInputController(this) }

    internal val strokeEncodeAccentColor: Int
        get() = tone(Color.rgb(120, 190, 255), Color.rgb(20, 110, 220))

    /** Resolves whether the keyboard uses the dark palette from app preferences or OS fallback. */
    private val isDarkTheme: Boolean
        get() {
            val mirrored = getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("theme_mode", null)
            return when (mirrored) {
                "light" -> false
                "dark" -> true
                else -> (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) != Configuration.UI_MODE_NIGHT_NO
            }
        }

    internal fun tone(dark: Int, light: Int): Int = if (isDarkTheme) dark else light
    internal fun ui(zh: String, en: String) = if (englishUi) en else zh

    internal fun keyboardPalette(): ImePalette = ImePalette.resolve(isDarkTheme)
    internal fun interactionPolicy(): ImeInteractionPolicy = ImeInteractionPolicy.fromStoredRepeat(keyRepeatIntervalMs())
    internal fun emitKeyFeedback() { performKeyHaptic() }

    private fun refreshInteractionPolicy() {
        val policy = interactionPolicy()
        typingPanel?.applyInteractionPolicy(policy)
        voicePanel?.applyInteractionPolicy(policy)
        clipboardPanel?.applyInteractionPolicy(policy)
        strokeController.applyInteractionPolicy(policy)
    }

    internal fun isKeyboardEditingBlocked(): Boolean = dictationEditingLocked()
    internal fun buildKeyboardHeader(): View = buildVoiceHeader()
    internal fun isEnglishKeyboardUi(): Boolean = englishUi

    internal fun outputScript(text: String): String {
        if (!traditionalOutput) return text
        return runCatching { simplifiedToTraditional.transliterate(text) }.getOrDefault(text)
    }

    internal fun displayStrokeCode(code: String): CharSequence {
        val builder = android.text.SpannableStringBuilder()
        code.forEach { stroke ->
            when (stroke) {
                'h' -> builder.append('一')
                's' -> builder.append('丨')
                'p' -> builder.append('丿')
                'n' -> builder.append('丶')
                'z' -> {
                    val start = builder.length
                    builder.append(' ')
                    val align = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        android.text.style.DynamicDrawableSpan.ALIGN_CENTER
                    } else {
                        android.text.style.ImageSpan.ALIGN_BOTTOM
                    }
                    builder.setSpan(
                        android.text.style.ImageSpan(strokeFifthGlyphDrawable(), align),
                        start,
                        builder.length,
                        android.text.Spannable.SPAN_EXCLUSIVE_EXCLUSIVE,
                    )
                }
                '*' -> builder.append('＊')
                else -> builder.append(stroke)
            }
        }
        return builder
    }

    private fun strokeFifthGlyphDrawable(): android.graphics.drawable.Drawable {
        val sizePx = (14f * resources.displayMetrics.scaledDensity).toInt().coerceAtLeast(dp(12))
        val glyphPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = strokeEncodeAccentColor
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
            strokeWidth = sizePx * 0.09f
        }
        return object : android.graphics.drawable.Drawable() {
            override fun draw(canvas: Canvas) {
                val inkTop = 34.67f
                val inkBottom = 68f
                val marginFraction = 0.12f
                val boxHeight = bounds.height().toFloat()
                val unit = (boxHeight * (1f - 2f * marginFraction)) / (inkBottom - inkTop)
                val topPixels = bounds.top + boxHeight * marginFraction
                val cx = bounds.left + bounds.width() / 2f
                val path = Path().apply {
                    moveTo(cx + 1f * unit, topPixels)
                    lineTo(cx - 14f * unit, topPixels + (inkBottom - inkTop) * unit)
                    lineTo(cx + 16f * unit, topPixels + (inkBottom - inkTop) * unit)
                }
                canvas.drawPath(path, glyphPaint)
            }
            override fun setAlpha(alpha: Int) { glyphPaint.alpha = alpha }
            override fun setColorFilter(colorFilter: android.graphics.ColorFilter?) { glyphPaint.colorFilter = colorFilter }
            @Deprecated("Deprecated in Java", ReplaceWith("PixelFormat.TRANSLUCENT", "android.graphics.PixelFormat"))
            override fun getOpacity(): Int = android.graphics.PixelFormat.TRANSLUCENT
        }.apply { setBounds(0, 0, sizePx, sizePx) }
    }

    private fun restoreScriptPreference() {
        val preferences = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
        traditionalOutput = if (preferences.contains("stroke_traditional_output")) {
            preferences.getBoolean("stroke_traditional_output", false)
        } else {
            OpenLessAndroidPreferences.chineseScriptPreference(this) == "traditional"
        }
    }

    internal fun toggleScriptPreference() {
        traditionalOutput = !traditionalOutput
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).edit()
            .putBoolean("stroke_traditional_output", traditionalOutput)
            .apply()
        refreshInputView()
    }

    private fun restoreInputMode() {
        inputMode = when (getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("input_mode", "voice")) {
            "stroke" -> InputMode.STROKE
            "clipboard" -> InputMode.CLIPBOARD
            "english" -> InputMode.ENGLISH
            else -> InputMode.VOICE
        }
    }

    internal fun saveInputMode(mode: InputMode) {
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).edit()
            .putString("input_mode", mode.name.lowercase())
            .apply()
    }

    private fun restoreLatinInputMode() {
        val stored = getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("latin_input_mode", null)
        latinInputMode = when (stored) {
            "pinyin" -> LatinInputMode.PINYIN
            "english" -> LatinInputMode.ENGLISH
            else -> if (englishUi) LatinInputMode.ENGLISH else LatinInputMode.PINYIN
        }
    }

    private fun saveLatinInputMode(mode: LatinInputMode) {
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).edit()
            .putString("latin_input_mode", mode.name.lowercase())
            .apply()
    }

    /** Toggles between English and Pinyin input modes, clearing any partial composition. */
    private fun toggleLatinInputMode() {
        englishComposingWord.clear()
        englishCandidateQueryEpoch++
        clearPinyinComposingInEditor()
        rimePinyinController.clear()
        latinInputMode = latinInputMode.toggled()
        saveLatinInputMode(latinInputMode)
        clearEnglishAutoText()
        refreshLatinCandidateBar()
        performKeyHaptic()
        updateAutoShift(refresh = false)
        refreshInputView()
    }

    /** Populates or hides the shared candidate bar for the active Latin input mode. */
    private fun refreshLatinCandidateBar() {
        if (latinInputMode == LatinInputMode.PINYIN) {
            rimePinyinController.refresh { renderPinyinCandidates(it) }
        } else {
            updateEnglishCandidates()
        }
    }

    internal fun refreshLanguage() {
        val locale = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
            .getString("locale", null) ?: resources.configuration.locales[0].toLanguageTag()
        englishUi = !locale.startsWith("zh", ignoreCase = true)
    }

    private val clipboardManager by lazy { getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager }
    private val clipboardHistoryListener = android.content.ClipboardManager.OnPrimaryClipChangedListener {
        val text = clipboardManager.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)
            ?.coerceToText(this)?.toString()
        if (!text.isNullOrBlank()) {
            OpenLessClipboardHistory.recordCopy(this, text)
            offerClipboardQuickChip(text)
        }
    }

    private var learningMigrationComplete = false
    internal fun personalizedLearningAllowed(): Boolean {
        val editor = currentInputEditorInfo ?: return false
        return learningMigrationComplete && ImeLearningPolicy.allowsLearning(editor.inputType, editor.imeOptions)
    }

    override fun onCreate() {
        super.onCreate()
        microphoneGranted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        learningMigrationComplete = ImeLearningPolicy.migrate(this)
        refreshLanguage()
        restoreInputMode()
        restoreScriptPreference()
        restoreLatinInputMode()
        activeInstance = java.lang.ref.WeakReference(this)
        OpenLessOverlayBridge.imeListener = this
        OpenLessOverlayBridge.imeSessionListener = ::onImeSessionEvent
        startRuntimeService()
        strokeController.preloadAsync()
        rimePinyinController.preload()
        clipboardManager.addPrimaryClipChangedListener(clipboardHistoryListener)
        backendHeartbeatHandler.post(backendHeartbeatRunnable)
    }

    override fun onDestroy() {
        draftBar?.cancelInteractions()
        cancelImeSession()
        revokeProducerTarget()
        if (activeInstance?.get() === this) {
            activeInstance = null
        }
        if (OpenLessOverlayBridge.imeListener === this) {
            OpenLessOverlayBridge.imeListener = null
            OpenLessOverlayBridge.imeSessionListener = null
        }
        backendHeartbeatHandler.removeCallbacks(backendHeartbeatRunnable)
        keyboardHeader?.cancelInteractions()
        clipboardManager.removePrimaryClipChangedListener(clipboardHistoryListener)
        stopRuntimeService()
        strokeController.shutdown()
        if (englishCandidateProviderLazy.isInitialized()) englishCandidateProviderLazy.value.shutdown()
        rimePinyinController.shutdown()
        getSharedPreferences("openless_runtime", MODE_PRIVATE).edit().putBoolean("session_alive", false).apply()
        super.onDestroy()
    }

    override fun onEvaluateFullscreenMode(): Boolean = false

    internal fun keyboardPanelHeightPx(): Int = panelHeightPx(this)

    internal fun keyboardPanelHeightDp(): Int = panelHeightDp(this)

    internal fun keyboardRaiseHeightPx(): Int = raiseHeightPx(this)

    /** Wraps the key panel with an expandable bottom raise spacer. */
    private fun applyKeyboardRaise(content: View): View {
        val panelPx = keyboardPanelHeightPx()
        val raisePx = keyboardRaiseHeightPx()
        return RaisedKeyboardHost(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                panelPx + raisePx,
            )
            addView(
                content,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, panelPx),
            )
            addView(
                View(this@OpenLessImeService).apply {
                    setBackgroundColor(keyboardPalette().surface)
                    visibility = if (raisePx > 0) View.VISIBLE else View.GONE
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, raisePx),
            )
        }
    }

    override fun onCreateInputView(): View {
        val host = ImeSurfaceHost(this)
        surfaceHost = host
        rebuildSurfaceContent()
        return host.also { excludeFromSystemGestures(it) }
    }

    private fun rebuildSurfaceContent(): View {
        draftBar?.cancelInteractions()
        draftBar = null
        typingPanel?.closeTransientUi()
        clipboardPanel?.cancelInteractions()
        strokeController.cancelInteractions()
        keyboardHeader?.cancelInteractions()
        keyboardHeader = null
        clipboardPanel = null
        typingPanel = null
        voicePanel = null
        voiceButton = null
        status = null
        voiceRawHint = null
        voiceLinkWarning = null
        dictationResultRow = null
        undoRedoButton = null
        editResultButton = null
        refreshLanguage()
        val content = when {
            inputMode == InputMode.ENGLISH -> buildKeyboardView()
            inputMode == InputMode.STROKE -> strokeController.buildStrokeView()
            inputMode == InputMode.CLIPBOARD ->
                if (clipboardHistoryMode) buildClipboardHistoryView() else buildClipboardView()
            else -> buildVoiceInputView()
        }
        val keyboard = applyKeyboardRaise(content)
        keyboardSurface = keyboard
        val draft = buildDraftBar()
        surfaceHost?.render(keyboard, draft, draftEdit)
        appliedKeyboardFootprintKey = keyboardFootprintKey()
        return keyboard
    }

    private fun replaceSurfaceContent(): View {
        if (surfaceHost == null) {
            setInputView(onCreateInputView())
            return requireNotNull(keyboardSurface)
        }
        return rebuildSurfaceContent()
    }

    private fun buildVoiceInputView(): View {
        val palette = ImePalette.resolve(isDarkTheme)
        return ImeVoicePanel(
            this, palette, buildVoiceHeader(), englishUi,
            onVoiceGesture = ::handleVoiceGesture,
            onUndo = ::toggleUndoRedoDictation,
            onEdit = { openDictationEditDraft(requireSelection = false) },
            onEnter = { if (!dictationEditingLocked()) sendEnterKey() },
            onBackspace = { if (!dictationEditingLocked()) deleteBackward() },
            onAt = { if (!dictationEditingLocked()) currentInputConnection?.commitText("@", 1) },
            onRestart = ::restartApp,
            onFeedback = ::performKeyHaptic,
            interactionPolicy = interactionPolicy(),
        ).also { panel ->
            voicePanel = panel
            statusNormalColor = palette.secondaryText
            status = panel.status
            voiceButton = panel.voiceButton
            voiceRawHint = panel.modeHint
            voiceLinkWarning = panel.warning
            undoRedoButton = panel.undo
            editResultButton = panel.edit
            dictationResultRow = panel.resultRow
            updateStatus(currentMessage)
        }
    }

    private fun dictationEditingLocked(): Boolean = voiceUiState().editorLocked

    private fun ownsImeRequest(): Boolean = activeImeOwner?.matches(sessionEpoch, imeRequestId) == true
    private fun hasForeignVoiceActivity(): Boolean = (externalRecording || externalProcessing) && !ownsImeRequest()

    private fun voiceUiState(): ImeVoiceUiSnapshot {
        val foreign = hasForeignVoiceActivity()
        return ImeVoiceUiProjection.fromLegacy(
            state, recording || externalRecording, processing || externalProcessing, cloudNoteSubmitting,
            rawModeArmed && !foreign, quickNoteArmed && !foreign, (cloudNoteArmed || pendingCloudArm) && !foreign,
            displayStatus(currentMessage), if (foreign) 0f else latestVoiceLevel,
            awaitingStart = ownsImeRequest() && recording && imeSessionId == null,
        ).withEligibility(ownsImeRequest(), microphoneGranted, isSensitiveField(currentInputEditorInfo), foreign)
    }

    private fun handleVoiceGesture(action: ImeVoiceGesture) {
        if (hasForeignVoiceActivity()) { renderVoiceUi(); return }
        if (processing && action != ImeVoiceGesture.CANCEL) return
        when (action) {
            ImeVoiceGesture.TAP -> toggleDictation()
            ImeVoiceGesture.CANCEL -> if (recording || processing) cancelDictation()
            ImeVoiceGesture.REVIEW_CLOUD -> {
                if (recording && (cloudNoteArmed || pendingCloudArm)) {
                    cloudNoteReviewArmed = true
                    toggleDictation()
                }
            }
            ImeVoiceGesture.RAW -> {
                if (!recording) toggleDictation()
                if (recording) {
                    quickNoteArmed = false
                    rawModeArmed = true
                    performDoubleKeyHaptic()
                    updateStatus(currentMessage)
                }
            }
            ImeVoiceGesture.QUICK_NOTE -> {
                if (!recording) toggleDictation()
                if (recording) {
                    rawModeArmed = false
                    quickNoteArmed = true
                    performDoubleKeyHaptic()
                    updateStatus(currentMessage)
                }
            }
            ImeVoiceGesture.CLOUD_NOTE -> {
                val prefs = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
                val hasDestination = !prefs.getString("key_cloud_note_webhook_url", "").isNullOrBlank() &&
                    !prefs.getString("key_cloud_note_webhook_token", "").isNullOrBlank()
                if (!hasDestination) {
                    updateStatus(ui("请先配置云笔记地址和 Token，未开始云笔记听写", "Configure the Cloud note URL and token first; recording was not changed"))
                    return
                }
                if (!recording) toggleDictation(initialCloud = true)
                if (recording) {
                    cloudNoteArmed = true
                    performDoubleKeyHaptic()
                    updateStatus(currentMessage)
                }
            }
        }
    }

    private fun buildVoiceHeader(): ImeKeyboardHeader = ImeKeyboardHeader(
        this, keyboardPalette(), buildModeToggle(), brandLogoBitmap,
        onSettings = ::openSettings,
        onKeyboardSettings = ::openKeyboardSettings,
        onModeStep = ::swipeInputMode,
        onHide = ::hideKeyboardPanel,
    ).also {
        keyboardHeader = it
        backendLinkIndicator = it.indicator
        updateBackendLinkIndicator()
    }

    internal fun refreshInputView() {
        if (inputMode == InputMode.STROKE && appliedKeyboardFootprintKey == keyboardFootprintKey() &&
            strokeController.refreshPanel()) return
        if (inputMode == InputMode.CLIPBOARD && clipboardPanel != null &&
            appliedKeyboardFootprintKey == keyboardFootprintKey()) {
            renderClipboardPanel()
            return
        }
        if (inputMode == InputMode.ENGLISH && typingPanel != null &&
            appliedKeyboardFootprintKey == keyboardFootprintKey()) {
            renderTypingKeyboard()
            refreshLatinCandidateBar()
            return
        }
        replaceSurfaceContent()
    }

    /** Rebuilds the input view and slides content below the anchored header from [slideDirection]. */
    private fun refreshInputView(slideDirection: Int) {
        val keyboard = replaceSurfaceContent()
        val offset = resources.displayMetrics.widthPixels.toFloat() * slideDirection
        val container = when (keyboard) {
            is RaisedKeyboardHost -> keyboard.getChildAt(0) as? ViewGroup
            is ViewGroup -> keyboard
            else -> null
        } ?: return
        for (index in 1 until container.childCount) {
            val child = container.getChildAt(index)
            child.translationX = offset
            child.animate()
                .translationX(0f)
                .setDuration(180L)
                .setInterpolator(android.view.animation.DecelerateInterpolator())
                .start()
        }
    }

    private fun buildDivider(): View = View(this).apply { setBackgroundColor(tone(Color.rgb(68, 68, 68), Color.rgb(215, 215, 218))) }

    internal fun buildModeToggle(): View = ImeModeBar(
        this, ImePalette.resolve(isDarkTheme),
        listOf(ui("语音", "Voice"), ui("笔画", "Stroke"), ui("编辑", "Edit"), ui("键盘", "Keys")),
        inputMode.ordinal,
    ) { index ->
        val selected = InputMode.entries[index]
        val direction = when {
            selected.ordinal > inputMode.ordinal -> 1
            selected.ordinal < inputMode.ordinal -> -1
            else -> null
        }
        selectInputMode(selected, slideDirection = direction)
    }

    private fun selectInputMode(selected: InputMode, slideDirection: Int? = null) {
        if (recording || processing) cancelDictation()
        inputMode = selected
        saveInputMode(selected)
        englishLayer = EnglishLayer.LETTERS
        englishComposingWord.clear()
        englishCandidateQueryEpoch++
        clearPinyinComposingInEditor()
        rimePinyinController.clear()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForModeSwitch()
        clipboardSelectionMode = false
        clipboardSelectionAnchor = -1
        clipboardSelectionActive = -1
        clipboardHistoryMode = false
        clipboardHistoryCategory = OpenLessClipboardHistory.Category.ALL
        shiftState = ShiftState.OFF
        autoShift = false
        clearEnglishAutoText()
        updateAutoShift(refresh = false)
        if (slideDirection != null) refreshInputView(slideDirection) else refreshInputView()
    }

    /** Steps input mode along InputMode.entries by [direction], clamped at ends. */
    internal fun swipeInputMode(direction: Int) {
        val modes = InputMode.entries
        val next = modes[(inputMode.ordinal + direction).coerceIn(0, modes.lastIndex)]
        if (next != inputMode) selectInputMode(next, slideDirection = direction)
    }

    private var typingPanel: ImeTypingPanel? = null

    private fun buildKeyboardView(): View {
        var viewVoiceOwner = typingVoiceOwner
        return ImeTypingPanel(
            this,
            ImePalette.resolve(isDarkTheme),
            buildVoiceHeader(),
            onAction = ::handleTypingAction,
            onFeedback = ::performKeyHaptic,
            onVoiceStart = {
                if (recording || processing) {
                    false
                } else if (!rimePinyinController.isEmpty()) {
                    updateStatus(ui("请先确认拼音候选，再开始说话", "Confirm the Pinyin candidate before speaking"))
                    false
                } else {
                    finalizeEnglishComposingWord()
                    if (!recording && !processing) toggleDictation()
                    if (recording) {
                        viewVoiceOwner = ImeRequestOwner(sessionEpoch, imeRequestId)
                        typingVoiceOwner = viewVoiceOwner
                    }
                    recording
                }
            },
            onVoiceEnd = { cancelled ->
                val owner = viewVoiceOwner
                if (owner != null && owner == typingVoiceOwner && owner.matches(sessionEpoch, imeRequestId)) {
                    if (cancelled) {
                        viewVoiceOwner = null
                        typingVoiceOwner = null
                        if (recording || processing) cancelDictation()
                    } else if (recording) {
                        toggleDictation()
                    }
                }
            },
            interfaceEnglish = englishUi,
            interactionPolicy = interactionPolicy(),
            onClearPreedit = ::clearPinyinEncoding,
            onCommitRawPreedit = ::commitRawPinyinInput,
            onCursorMove = ::handleTypingCursorMove,
            onDeleteWord = ::handleTypingDeleteWord,
        ).also {
            typingPanel = it
            renderTypingKeyboard()
            refreshLatinCandidateBar()
            renderClipboardQuickChip()
            renderVoiceUi()
        }
    }

    private fun renderTypingKeyboard() {
        typingPanel?.renderKeyboard(
            ImeKeyboardLayer.valueOf(englishLayer.name),
            if (latinInputMode == LatinInputMode.PINYIN) ImeTypingLanguage.PINYIN else ImeTypingLanguage.ENGLISH,
            when (shiftState) {
                ShiftState.OFF -> ImeLetterCase.LOWER
                ShiftState.SHIFT_ONCE -> ImeLetterCase.SHIFT
                ShiftState.CAPS_LOCK -> ImeLetterCase.CAPS_LOCK
            },
            editorActionLabel(),
            englishUi,
        )
    }

    private fun editorActionLabel(): String {
        val options = currentInputEditorInfo?.imeOptions ?: 0
        if (draftEdit != null || options and EditorInfo.IME_FLAG_NO_ENTER_ACTION != 0) return ui("换行", "Return")
        return when (options and EditorInfo.IME_MASK_ACTION) {
            EditorInfo.IME_ACTION_SEARCH -> ui("搜索", "Search")
            EditorInfo.IME_ACTION_SEND -> ui("发送", "Send")
            EditorInfo.IME_ACTION_GO -> ui("前往", "Go")
            EditorInfo.IME_ACTION_NEXT -> ui("下一项", "Next")
            EditorInfo.IME_ACTION_DONE -> ui("完成", "Done")
            else -> ui("换行", "Return")
        }
    }

    private fun handleTypingAction(action: ImeKeyAction) {
        if (recording || processing) return
        when (action) {
            is ImeKeyAction.Text -> commitEnglishChar(action.value)
            ImeKeyAction.Backspace -> englishDeleteBackward()
            ImeKeyAction.Shift -> cycleEnglishShift()
            ImeKeyAction.Language -> toggleLatinInputMode()
            ImeKeyAction.ToggleNumbers -> handleEnglishBottomModeToggle()
            ImeKeyAction.ToggleSymbols -> handleEnglishRow3ModeToggle()
            ImeKeyAction.Space -> {
                if (latinInputMode == LatinInputMode.PINYIN) {
                    rimePinyinController.space { renderPinyinCandidates(it) }
                } else {
                    finalizeEnglishComposingWord()
                    commitEnglishSpace()
                }
            }
            ImeKeyAction.Enter -> {
                if (latinInputMode != LatinInputMode.PINYIN) finalizeEnglishComposingWord()
                sendEnterKey()
            }
        }
    }

    private fun handleEnglishBottomModeToggle() {
        englishLayer = if (englishLayer == EnglishLayer.LETTERS) EnglishLayer.NUMBERS else EnglishLayer.LETTERS
        shiftState = ShiftState.OFF
        autoShift = false
        finalizeEnglishComposingWord()
        updateAutoShift(refresh = false)
        refreshInputView()
    }

    private fun handleEnglishRow3ModeToggle() {
        englishLayer = if (englishLayer == EnglishLayer.NUMBERS) EnglishLayer.SYMBOLS else EnglishLayer.NUMBERS
        refreshInputView()
    }

    private fun cycleEnglishShift() {
        shiftState = when {
            autoShift && shiftState == ShiftState.SHIFT_ONCE -> ShiftState.OFF
            shiftState == ShiftState.OFF -> ShiftState.SHIFT_ONCE
            shiftState == ShiftState.SHIFT_ONCE -> ShiftState.CAPS_LOCK
            else -> ShiftState.OFF
        }
        autoShift = false
        applyShiftState()
    }

    /** Toggles one-shot auto-shift on at sentence starts and off when leaving them. */
    private fun updateAutoShift(refresh: Boolean = true) {
        if (shiftState == ShiftState.CAPS_LOCK || (shiftState == ShiftState.SHIFT_ONCE && !autoShift)) return
        val applies = inputMode == InputMode.ENGLISH &&
            latinInputMode == LatinInputMode.ENGLISH &&
            englishLayer == EnglishLayer.LETTERS &&
            EnglishAutoText.allowsAutoCapitals(currentInputEditorInfo?.inputType ?: 0)
        val wanted = applies && currentInputConnection
            ?.getTextBeforeCursor(EnglishAutoText.SENTENCE_LOOKBEHIND, 0)
            ?.let { EnglishAutoText.isSentenceStart(it) } == true
        val next = when {
            wanted && shiftState == ShiftState.OFF -> ShiftState.SHIFT_ONCE
            !wanted && autoShift -> ShiftState.OFF
            else -> return
        }
        shiftState = next
        autoShift = next == ShiftState.SHIFT_ONCE
        if (refresh) applyShiftState()
    }

    private fun englishEditAnchor(connection: android.view.inputmethod.InputConnection): EnglishEditAnchor? {
        val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0) ?: return null
        if (extracted.selectionStart < 0 || extracted.selectionStart != extracted.selectionEnd) return null
        return EnglishEditAnchor(connection, extracted.startOffset + extracted.selectionStart)
    }

    private fun clearEnglishAutoText() {
        englishAutoSpace = null
        lastEnglishSpace = null
        lastEnglishSpaceAt = 0L
    }

    private fun invalidateEnglishAutoTextSelection(start: Int, end: Int) {
        if (start != end || start < 0) {
            clearEnglishAutoText()
            return
        }
        if (englishAutoSpace?.offset != start) englishAutoSpace = null
        if (lastEnglishSpace?.offset != start) {
            lastEnglishSpace = null
            lastEnglishSpaceAt = 0L
        }
    }

    private fun commitEnglishSpace() {
        val connection = currentInputConnection ?: return
        val now = android.os.SystemClock.uptimeMillis()
        val position = englishEditAnchor(connection)
        val elapsed = now - lastEnglishSpaceAt
        val quickSecondTap = lastEnglishSpace != null && lastEnglishSpace == position &&
            elapsed >= 0L && elapsed < DOUBLE_SPACE_WINDOW_MS
        clearEnglishAutoText()
        if (quickSecondTap &&
            latinInputMode == LatinInputMode.ENGLISH &&
            !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0) &&
            EnglishAutoText.doubleSpaceMakesFullStop(connection.getTextBeforeCursor(2, 0) ?: "")
        ) {
            if (connection.deleteSurroundingText(1, 0)) connection.commitText(". ", 1)
            return
        }
        if (connection.commitText(" ", 1)) {
            lastEnglishSpace = englishEditAnchor(connection)
            lastEnglishSpaceAt = now
        }
    }

    private fun englishDeleteBackward() {
        if (latinInputMode == LatinInputMode.PINYIN) {
            rimePinyinController.backspace({ renderPinyinCandidates(it) }, {
                rimePinyinController.resetAssociationContext()
                deleteBackward()
            })
            return
        }
        clearEnglishAutoText()
        deleteBackward()
        if (englishComposingWord.isNotEmpty()) {
            englishComposingWord.deleteCharAt(englishComposingWord.length - 1)
        }
        updateEnglishCandidates()
    }

    private class LatinCandidate(val label: String, val longPress: (() -> Unit)?, val action: () -> Unit)

    private fun populateLatinCandidateRow(
        candidates: List<LatinCandidate>,
        leadingLabel: String? = null,
        statusHint: String? = null,
    ) {
        val epoch = sessionEpoch
        typingPanel?.submitCandidates(candidates.map { candidate ->
            ImeTypingPanel.Candidate(
                candidate.label,
                select = { if (epoch == sessionEpoch && inputMode == InputMode.ENGLISH) candidate.action() },
                forget = candidate.longPress?.let { action ->
                    { if (epoch == sessionEpoch && inputMode == InputMode.ENGLISH) action() }
                },
            )
        }, leadingLabel, statusHint)
    }

    private fun syncPinyinComposingText(preedit: String?) {
        val connection = currentInputConnection
        val allowed = connection != null &&
            inputMode == InputMode.ENGLISH &&
            latinInputMode == LatinInputMode.PINYIN &&
            !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)
        if (allowed && !preedit.isNullOrEmpty()) {
            connection.setComposingText(preedit, 1)
            pinyinComposingActive = true
            pinyinComposingConnection = connection
        } else {
            clearPinyinComposingInEditor()
        }
    }

    /** Clears the pinyin composing span only if its owning connection is still current. */
    private fun clearPinyinComposingInEditor() {
        if (!pinyinComposingActive) return
        val owner = pinyinComposingConnection
        dropPinyinComposingState()
        if (owner == null || owner !== currentInputConnection) return
        owner.setComposingText("", 1)
        owner.finishComposingText()
    }

    private fun dropPinyinComposingState() {
        pinyinComposingActive = false
        pinyinComposingConnection = null
    }

    private fun clearPinyinEncoding() {
        clearPinyinComposingInEditor()
        rimePinyinController.clear()
        renderPinyinCandidates(emptyList())
    }

    private fun commitRawPinyinInput() {
        if (latinInputMode != LatinInputMode.PINYIN || ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) return
        rimePinyinController.commitRawInput({ renderPinyinCandidates(it) }, {})
    }

    private fun handleTypingCursorMove(delta: Int) {
        if (delta == 0) return
        if (latinInputMode == LatinInputMode.PINYIN && !rimePinyinController.isEmpty()) return
        finalizeEnglishComposingWord()
        val key = if (delta > 0) android.view.KeyEvent.KEYCODE_DPAD_RIGHT else android.view.KeyEvent.KEYCODE_DPAD_LEFT
        sendClipboardCursorKey(key)
    }

    private fun handleTypingDeleteWord() {
        if (latinInputMode == LatinInputMode.PINYIN && !rimePinyinController.isEmpty()) {
            clearPinyinEncoding()
            return
        }
        clearEnglishAutoText()
        finalizeEnglishComposingWord()
        val connection = currentInputConnection ?: return
        val selected = connection.getSelectedText(0)?.toString()
        if (!selected.isNullOrEmpty()) {
            if (connection.commitText("", 1)) offerUndoDeleteChip(selected)
            return
        }
        val before = connection.getTextBeforeCursor(24, 0)?.toString().orEmpty()
        if (before.isEmpty()) return
        val deleteLen = computeWordDeleteLength(before)
        if (deleteLen <= 0) return
        val removed = before.takeLast(deleteLen)
        if (connection.deleteSurroundingText(deleteLen, 0)) {
            rimePinyinController.resetAssociationContext()
            offerUndoDeleteChip(removed)
        }
    }

    private fun computeWordDeleteLength(before: String): Int {
        var idx = before.length
        while (idx > 0 && before[idx - 1].isWhitespace()) idx--
        if (idx == 0) return before.length
        val last = before[idx - 1]
        if (last.isLetterOrDigit() && last.code < 128) {
            while (idx > 0 && (before[idx - 1].isLetterOrDigit() && before[idx - 1].code < 128 || before[idx - 1] == '\'')) idx--
        } else if (last in '\u4e00'..'\u9fff') {
            var chars = 0
            while (idx > 0 && chars < 4 && before[idx - 1] in '\u4e00'..'\u9fff') {
                idx--
                chars++
            }
        } else {
            idx--
        }
        return (before.length - idx).coerceAtLeast(1)
    }

    private fun offerUndoDeleteChip(deleted: String) {
        if (deleted.isEmpty() || isSensitiveField(currentInputEditorInfo)) return
        quickChipPayload = deleted
        val preview = deleted.replace('\n', ' ').take(10)
        quickChipLabel = ui("撤销删除「$preview」", "Undo \"$preview\"")
        quickChipExpiresAtMs = android.os.SystemClock.elapsedRealtime() + 15_000L
        quickChipIsUndoDelete = true
        renderClipboardQuickChip()
    }

    private fun offerClipboardQuickChip(rawText: String) {
        val trimmed = rawText.trim()
        if (trimmed.isEmpty() || trimmed.length > 200) return
        val otp = extractVerificationCode(trimmed)
        if (otp != null) {
            quickChipPayload = otp
            quickChipLabel = ui("验证码: $otp", "Code: $otp")
        } else {
            quickChipPayload = trimmed
            val preview = trimmed.replace('\n', ' ').take(18)
            quickChipLabel = ui("粘贴: $preview", "Paste: $preview")
        }
        quickChipExpiresAtMs = android.os.SystemClock.elapsedRealtime() + 120_000L
        quickChipIsUndoDelete = false
        renderClipboardQuickChip()
    }

    private fun extractVerificationCode(text: String): String? {
        if (text.matches(Regex("\\d{4,8}"))) return text
        val hasCue = text.contains("验证码") || text.contains("校验码") || text.contains("动态码") ||
            text.contains("code", ignoreCase = true) || text.contains("otp", ignoreCase = true)
        if (!hasCue) return null
        return Regex("(?<!\\d)(\\d{4,8})(?!\\d)").find(text)?.groupValues?.getOrNull(1)
    }

    private fun dismissQuickChip() {
        quickChipPayload = null
        quickChipLabel = null
        quickChipExpiresAtMs = 0L
        quickChipIsUndoDelete = false
        typingPanel?.setClipboardSuggestion(null, {}, {})
    }

    private fun renderClipboardQuickChip() {
        val panel = typingPanel ?: return
        val now = android.os.SystemClock.elapsedRealtime()
        val payload = quickChipPayload
        val label = quickChipLabel
        if (payload == null || label == null || now > quickChipExpiresAtMs ||
            (!quickChipIsUndoDelete && isSensitiveField(currentInputEditorInfo))
        ) {
            panel.setClipboardSuggestion(null, {}, {})
            return
        }
        panel.setClipboardSuggestion(
            label,
            onPaste = {
                val connection = currentInputConnection
                if (connection != null && connection.commitText(payload, 1)) {
                    performKeyHaptic()
                    dismissQuickChip()
                }
            },
            onDismiss = ::dismissQuickChip,
        )
    }

    /** Sends cursor movement keys, extending selection via setSelection when selection mode is on. */
    private fun sendClipboardCursorKey(code: Int) {
        val connection = currentInputConnection ?: return
        val isLeft = code == android.view.KeyEvent.KEYCODE_DPAD_LEFT
        val isRight = code == android.view.KeyEvent.KEYCODE_DPAD_RIGHT
        if (clipboardSelectionMode && (isLeft || isRight)) {
            val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0)
            val previous = if (clipboardSelectionAnchor >= 0 && clipboardSelectionActive >= 0) {
                ImeSelectionRange(clipboardSelectionAnchor, clipboardSelectionActive)
            } else null
            val range = ImeSelectionPolicy.extend(
                extracted?.text, extracted?.startOffset ?: -1,
                extracted?.selectionStart ?: -1, extracted?.selectionEnd ?: -1,
                previous, if (isRight) 1 else -1,
            )
            if (range != null && connection.setSelection(minOf(range.anchor, range.active), maxOf(range.anchor, range.active))) {
                clipboardSelectionAnchor = range.anchor
                clipboardSelectionActive = range.active
            } else {
                clipboardSelectionAnchor = -1
                clipboardSelectionActive = -1
            }
            return
        }
        val now = android.os.SystemClock.uptimeMillis()
        connection.sendKeyEvent(android.view.KeyEvent(now, now, android.view.KeyEvent.ACTION_DOWN, code, 0))
        connection.sendKeyEvent(android.view.KeyEvent(now, now, android.view.KeyEvent.ACTION_UP, code, 0))
    }

    private var clipboardPanel: ImeClipboardPanel? = null

    private fun buildClipboardView(): View = buildClipboardSurface()
    private fun buildClipboardHistoryView(): View = buildClipboardSurface()

    private fun buildClipboardSurface(): View = ImeClipboardPanel(
        this, keyboardPalette(), buildVoiceHeader(), englishUi,
        onCommand = ::handleClipboardCommand,
        onCategory = { category ->
            if (clipboardActionCurrent(sessionEpoch)) {
                OpenLessClipboardHistory.Category.entries.firstOrNull { it.name == category }?.let {
                    clipboardHistoryCategory = it
                    renderClipboardPanel()
                }
            }
        },
        onFeedback = ::performKeyHaptic,
        interactionPolicy = interactionPolicy(),
    ).also {
        clipboardPanel = it
        renderClipboardPanel()
    }

    private fun clipboardActionCurrent(epoch: Long): Boolean =
        epoch == sessionEpoch && inputMode == InputMode.CLIPBOARD && isInputViewShown && !dictationEditingLocked()

    private fun renderClipboardPanel() {
        val panel = clipboardPanel ?: return
        val epoch = sessionEpoch
        val all = OpenLessClipboardHistory.load(this).distinctBy { it.text }
        val vocabulary = if (clipboardHistoryMode && isBackendReady()) {
            runCatching {
                val array = org.json.JSONArray(OpenLessNative.nativeVocabularyPhrases())
                (0 until array.length()).mapTo(mutableSetOf()) { array.getString(it) }
            }.getOrDefault(emptySet())
        } else emptySet()
        fun item(entry: ClipboardEntry) = ImeClipboardPanel.Item(
            text = entry.text,
            favorite = entry.favorite,
            inDictionary = entry.text in vocabulary,
            select = {
                if (clipboardActionCurrent(epoch)) pasteClipboardHistory(entry.text)
            },
            toggleFavorite = {
                if (clipboardActionCurrent(epoch)) {
                    OpenLessClipboardHistory.toggleFavorite(this, entry.text)
                    renderClipboardPanel()
                }
            },
            remove = {
                if (clipboardActionCurrent(epoch)) {
                    OpenLessClipboardHistory.delete(this, entry.text)
                    renderClipboardPanel()
                }
            },
            toggleDictionary = {
                if (clipboardActionCurrent(epoch)) toggleClipboardDictionary(entry.text, entry.text in vocabulary)
            },
        )
        panel.render(
            epoch, clipboardHistoryMode, clipboardSelectionMode, clipboardHistoryCategory.name,
            OpenLessClipboardHistory.filter(all, clipboardHistoryCategory).map(::item),
            all.take(3).map(::item),
        )
        panel.setBlocked(dictationEditingLocked())
    }

    private fun pasteClipboardHistory(text: String) {
        if (currentInputConnection?.commitText(text, 1) == true) {
            OpenLessClipboardHistory.recordCopy(this, text)
            clipboardHistoryMode = false
            renderClipboardPanel()
        } else {
            OpenLessNativeNotice.makeText(this, ui("输入连接已失效，未粘贴", "Editor unavailable; nothing pasted"), Toast.LENGTH_SHORT).show()
        }
    }

    private fun toggleClipboardDictionary(text: String, present: Boolean) {
        if (!isBackendReady()) {
            ensureBackendReady()
            OpenLessNativeNotice.makeText(this, ui("词典服务正在准备，请稍后重试", "Dictionary is preparing; please retry"), Toast.LENGTH_SHORT).show()
            return
        }
        runCatching {
            if (present) OpenLessNative.nativeRemoveVocabularyWord(text) else OpenLessNative.nativeAddVocabularyWord(text)
        }.onSuccess { renderClipboardPanel() }.onFailure {
            OpenLessNativeNotice.makeText(this, ui("词典操作失败，请重试", "Dictionary operation failed; please retry"), Toast.LENGTH_SHORT).show()
        }
    }

    private fun handleClipboardCommand(command: String) {
        if (!clipboardActionCurrent(sessionEpoch)) return
        when (command) {
            "range" -> {
                clipboardSelectionMode = !clipboardSelectionMode
                clipboardSelectionAnchor = -1
                clipboardSelectionActive = -1
                renderClipboardPanel()
            }
            "left" -> sendClipboardCursorKey(android.view.KeyEvent.KEYCODE_DPAD_LEFT)
            "right" -> sendClipboardCursorKey(android.view.KeyEvent.KEYCODE_DPAD_RIGHT)
            "up" -> sendClipboardCursorKey(android.view.KeyEvent.KEYCODE_DPAD_UP)
            "down" -> sendClipboardCursorKey(android.view.KeyEvent.KEYCODE_DPAD_DOWN)
            "all" -> currentInputConnection?.performContextMenuAction(android.R.id.selectAll)
            "copy" -> currentInputConnection?.performContextMenuAction(android.R.id.copy)
            "paste" -> currentInputConnection?.performContextMenuAction(android.R.id.paste)
            "backspace" -> deleteBackward()
            "history" -> {
                if (!isBackendReady()) ensureBackendReady()
                clipboardHistoryMode = true
                renderClipboardPanel()
            }
            "close_history" -> { clipboardHistoryMode = false; renderClipboardPanel() }
            "clear_history" -> { OpenLessClipboardHistory.clearNonFavorites(this); renderClipboardPanel() }
            "edit" -> openDictationEditDraft(requireSelection = true)
        }
    }

    private fun keyRepeatIntervalMs(): Long {
        return getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
            .getLong("key_haptic_repeat_interval_ms", 60L)
            .coerceIn(30L, 200L)
    }

    private fun performKeyHaptic() {
        val preferences = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
        if (!preferences.getBoolean("key_haptic_enabled", true)) return
        val durationMs = preferences.getLong("key_haptic_duration_ms", 12L).coerceIn(1L, 500L)
        val amplitude = preferences.getInt("key_haptic_amplitude", 55).coerceIn(1, 255)
        runCatching {
            val vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                (getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as VibratorManager).defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                vibrator.vibrate(VibrationEffect.createOneShot(durationMs, amplitude))
            } else {
                @Suppress("DEPRECATION")
                vibrator.vibrate(durationMs)
            }
        }.onFailure { error ->
            android.util.Log.w("OpenLessImeService", "key haptic failed durationMs=$durationMs amplitude=$amplitude", error)
        }
    }

    private fun performDoubleKeyHaptic() {
        performKeyHaptic()
        android.os.Handler(Looper.getMainLooper()).postDelayed({ performKeyHaptic() }, keyRepeatIntervalMs())
    }

    private fun applyShiftState() {
        if (inputMode == InputMode.ENGLISH) renderTypingKeyboard()
    }

    private fun commitEnglishChar(char: String) {
        if (char.isEmpty()) return
        if (latinInputMode == LatinInputMode.PINYIN && !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) {
            if (char.length == 1 && char[0].isLetter()) {
                rimePinyinController.appendLetter(char[0]) { renderPinyinCandidates(it) }
                consumeShiftOnce()
                return
            }
            val mapped = smartPinyinPunctuation(char)
            rimePinyinController.insertLiteral(mapped) { renderPinyinCandidates(it) }
            return
        }
        val connection = currentInputConnection ?: return
        val replaceAutoSpace = englishAutoSpace != null && englishAutoSpace == englishEditAnchor(connection) &&
            EnglishAutoText.swallowsAutoSpace(char) && connection.getTextBeforeCursor(1, 0)?.toString() == " "
        clearEnglishAutoText()
        if (replaceAutoSpace) {
            if (!connection.deleteSurroundingText(1, 0) || !connection.commitText("$char ", 1)) return
            englishAutoSpace = englishEditAnchor(connection)
            finalizeEnglishComposingWord()
            consumeShiftOnce()
            return
        }
        if (!connection.commitText(char, 1)) return
        if (personalizedLearningAllowed() && char.length == 1 && char[0].isLetter()) {
            englishComposingWord.append(char.lowercase())
            updateEnglishCandidates()
        } else {
            finalizeEnglishComposingWord()
        }
        consumeShiftOnce()
    }

    private fun consumeShiftOnce() {
        if (shiftState != ShiftState.SHIFT_ONCE) return
        shiftState = ShiftState.OFF
        autoShift = false
        applyShiftState()
    }

    private fun finalizeEnglishComposingWord() {
        if (englishComposingWord.isNotEmpty()) {
            val word = englishComposingWord.toString()
            if (personalizedLearningAllowed() && englishSuggestionsEnabled() && word.length >= 2) {
                englishCandidateProvider.recordCommit(word)
            }
            englishComposingWord.clear()
        }
        updateEnglishCandidates()
    }

    private fun englishSuggestionsEnabled(): Boolean =
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getBoolean("english_suggestions_enabled", true)

    /** Queries EnglishCandidateProvider for the current prefix, discarding stale epochs. */
    private fun updateEnglishCandidates() {
        val epoch = ++englishCandidateQueryEpoch
        if (typingPanel == null) return
        if (!personalizedLearningAllowed() || !englishSuggestionsEnabled()) {
            renderEnglishCandidates(emptyList())
            return
        }
        val prefix = englishComposingWord.toString()
        if (prefix.isEmpty()) {
            renderEnglishCandidates(emptyList())
            return
        }
        englishCandidateProvider.queryTopN(prefix, ENGLISH_CANDIDATE_QUERY_LIMIT) { results ->
            if (epoch == englishCandidateQueryEpoch) renderEnglishCandidates(results)
        }
    }

    private fun renderEnglishCandidates(words: List<String>) {
        populateLatinCandidateRow(
            words.map { word -> LatinCandidate(word, longPress = { forgetEnglishCandidate(word) }) { selectEnglishCandidate(word) } },
        )
    }

    /** Replaces the verified typed prefix before the cursor with [word] plus a space. */
    private fun selectEnglishCandidate(word: String) {
        if (!personalizedLearningAllowed()) return
        val connection = currentInputConnection ?: return
        val typed = englishComposingWord.toString()
        var typedPrefix = ""
        for (length in typed.length downTo 1) {
            val actual = connection.getTextBeforeCursor(length, 0)?.toString()
            if (actual != null && actual.equals(typed.takeLast(length), ignoreCase = true)) {
                typedPrefix = actual
                connection.deleteSurroundingText(length, 0)
                break
            }
        }
        val candidate = EnglishAutoText.candidateText(word, typedPrefix, shiftState == ShiftState.CAPS_LOCK)
        clearEnglishAutoText()
        if (!connection.commitText("$candidate ", 1)) return
        englishAutoSpace = englishEditAnchor(connection)
        englishCandidateProvider.recordCommit(word)
        englishComposingWord.clear()
        updateEnglishCandidates()
        performKeyHaptic()
    }

    private fun forgetEnglishCandidate(word: String) {
        if (!englishCandidateProvider.isCustomWord(word)) return
        englishCandidateProvider.forgetCustomWord(word)
        performKeyHaptic()
        OpenLessNativeNotice.makeText(this, ui("已移除“$word”", "Removed \"$word\""), Toast.LENGTH_SHORT).show()
        updateEnglishCandidates()
    }

    private fun smartPinyinPunctuation(char: String): String {
        if (char.length != 1) return char
        val ch = char[0]
        val afterDigit = rimePinyinController.isEmpty() &&
            currentInputConnection?.getTextBeforeCursor(1, 0)?.lastOrNull()?.isDigit() == true
        return when (ch) {
            ',' -> "，"
            '.' -> if (afterDigit) "." else "。"
            '。' -> if (afterDigit) "." else "。"
            ':' -> if (afterDigit) ":" else "："
            '?' -> "？"
            '!' -> "！"
            ';' -> "；"
            '(' -> "（"
            ')' -> "）"
            else -> char
        }
    }

    private fun renderPinyinCandidates(candidates: List<String>) {
        val preedit = rimePinyinController.currentPreedit().takeIf { it.isNotEmpty() }
        syncPinyinComposingText(preedit)
        val allowForget = personalizedLearningAllowed() && preedit != null
        populateLatinCandidateRow(
            candidates.map { char ->
                LatinCandidate(
                    char,
                    longPress = if (allowForget) ({ forgetPinyinCandidate(char) }) else null,
                ) { selectPinyinCandidate(char) }
            },
            leadingLabel = preedit,
            statusHint = rimePinyinController.statusHint(),
        )
    }

    private fun forgetPinyinCandidate(word: String) {
        if (!personalizedLearningAllowed()) return
        rimePinyinController.deleteCandidate(word, { renderPinyinCandidates(it) }) { deleted ->
            if (deleted) {
                performKeyHaptic()
                OpenLessNativeNotice.makeText(this, ui("已删除「$word」", "Removed \"$word\""), Toast.LENGTH_SHORT).show()
            }
        }
    }

    private fun selectPinyinCandidate(char: String) {
        if (ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) return
        rimePinyinController.selectCandidate(char) { renderPinyinCandidates(it) }
    }

    /** Deletes the active OS selection via empty commitText, or deletes backward at the cursor. */
    internal fun deleteBackward() {
        val connection = currentInputConnection ?: return
        val selected = connection.getSelectedText(0)
        if (!selected.isNullOrEmpty()) {
            connection.commitText("", 1)
        } else if (!connection.deleteSurroundingTextInCodePoints(1, 0)) {
            connection.sendKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_DEL))
            connection.sendKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, android.view.KeyEvent.KEYCODE_DEL))
        }
    }

    internal fun sendEnterKey() {
        clearEnglishAutoText()
        if (inputMode == InputMode.ENGLISH && latinInputMode == LatinInputMode.PINYIN &&
            !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) {
            rimePinyinController.confirmFirst({ renderPinyinCandidates(it) }, { sendEditorEnterKey() })
            return
        }
        sendEditorEnterKey()
    }

    private fun sendEditorEnterKey() {
        val connection = currentInputConnection ?: return
        val options = currentInputEditorInfo?.imeOptions ?: 0
        val action = options and EditorInfo.IME_MASK_ACTION
        if (draftEdit == null && options and EditorInfo.IME_FLAG_NO_ENTER_ACTION == 0 &&
            action != EditorInfo.IME_ACTION_NONE && action != EditorInfo.IME_ACTION_UNSPECIFIED &&
            connection.performEditorAction(action)) return
        connection.sendKeyEvent(android.view.KeyEvent(
            android.view.KeyEvent.ACTION_DOWN,
            android.view.KeyEvent.KEYCODE_ENTER,
        ))
        connection.sendKeyEvent(android.view.KeyEvent(
            android.view.KeyEvent.ACTION_UP,
            android.view.KeyEvent.KEYCODE_ENTER,
        ))
    }

    override fun onStartInput(attribute: EditorInfo?, restarting: Boolean) {
        cancelImeSession()
        revokeProducerTarget()
        closeDraft()
        super.onStartInput(attribute, restarting)
        keyboardHeader?.cancelInteractions()
        typingPanel?.closeTransientUi()
        clipboardPanel?.cancelInteractions()
        refreshLanguage()
        restoreInputMode()
        restoreScriptPreference()
        restoreLatinInputMode()
        strokeController.resetForNewInputSession()
        englishLayer = EnglishLayer.LETTERS
        if (autoShift) shiftState = ShiftState.OFF
        autoShift = false
        clearEnglishAutoText()
        englishComposingWord.clear()
        englishCandidateQueryEpoch++
        clearPinyinComposingInEditor()
        rimePinyinController.clear()
        rimePinyinController.resetAssociationContext()
        rimePinyinController.setLearningAllowed(personalizedLearningAllowed())
        rimePinyinController.bindCommit { text ->
            if (ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) false
            else if (currentInputConnection?.commitText(text, 1) == true) {
                dropPinyinComposingState()
                rimePinyinController.recordCommittedText(text)
                performKeyHaptic()
                true
            } else false
        }
        if (ImeLearningPolicy.isPassword(attribute?.inputType ?: 0) ||
            ImeEditorFieldPolicy.prefersNumeric(attribute?.inputType ?: 0)) {
            inputMode = InputMode.ENGLISH
            latinInputMode = LatinInputMode.ENGLISH
            if (ImeEditorFieldPolicy.prefersNumeric(attribute?.inputType ?: 0)) englishLayer = EnglishLayer.NUMBERS
        }
        renderEnglishCandidates(emptyList())
        startRuntimeService()
        sessionEpoch++
        updateProducerTarget(attribute, newTarget = true)
        recording = false
        processing = false
        lastDictationText = null
        dictationTextUndone = false
        if (isSensitiveField(attribute)) {
            updateStatus("敏感字段，已禁用听写")
        } else {
            setState("idle", "点击开始说话")
        }
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        producerViewActive = true
        updateProducerTarget(info)
        refreshInteractionPolicy()
        microphoneGranted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        renderVoiceUi()
        if (isBackendReady()) refreshAsrRoute()
        val key = keyboardFootprintKey()
        val rebuild = appliedKeyboardFootprintKey != key
        updateAutoShift(refresh = false)
        if (rebuild) {
            refreshInputView()
        } else if (inputMode == InputMode.ENGLISH && englishLayer == EnglishLayer.LETTERS) {
            applyShiftState()
            refreshLatinCandidateBar()
            renderClipboardQuickChip()
        } else if (inputMode == InputMode.ENGLISH) {
            renderTypingKeyboard()
            refreshLatinCandidateBar()
            renderClipboardQuickChip()
        } else if (inputMode == InputMode.CLIPBOARD) {
            renderClipboardPanel()
        } else if (inputMode == InputMode.STROKE) {
            strokeController.refreshPanel()
        }
    }

    private fun keyboardFootprintKey(): String =
        "${keyboardPanelHeightDp()}:${raiseHeightDp(this)}:$inputMode:$latinInputMode:${personalizedLearningAllowed()}:$isDarkTheme:$englishUi:draft=$draftToken:${draftEdit != null}"

    override fun onFinishInputView(finishingInput: Boolean) {
        draftBar?.cancelInteractions()
        keyboardHeader?.cancelInteractions()
        typingPanel?.closeTransientUi()
        clearEnglishAutoText()
        if (draftEdit != null && (recording || processing)) cancelDictation()
        closeDraft()
        clipboardPanel?.cancelInteractions()
        strokeController.cancelInteractions()
        if (nativeProducerBridge != null) {
            cancelImeSession()
            revokeProducerTarget()
        }
        super.onFinishInputView(finishingInput)
    }

    override fun onKeyDown(keyCode: Int, event: android.view.KeyEvent): Boolean {
        if (keyCode == android.view.KeyEvent.KEYCODE_BACK && draftEdit != null && isInputViewShown) {
            event.startTracking()
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: android.view.KeyEvent): Boolean {
        if (keyCode == android.view.KeyEvent.KEYCODE_BACK && draftEdit != null && event.isTracking && !event.isCanceled) {
            discardDraft()
            return true
        }
        return super.onKeyUp(keyCode, event)
    }

    override fun onFinishInput() {
        keyboardHeader?.cancelInteractions()
        typingPanel?.closeTransientUi()
        clipboardPanel?.cancelInteractions()
        clearEnglishAutoText()
        if (draftEdit != null && (recording || processing)) cancelDictation()
        closeDraft()
        cancelImeSession()
        revokeProducerTarget()
        englishCandidateQueryEpoch++
        englishComposingWord.clear()
        clearPinyinComposingInEditor()
        rimePinyinController.clear()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForNewInputSession()
        if (recording) {
            cancelImeSession()
        }
        recording = false
        processing = false
        lastDictationText = null
        dictationTextUndone = false
        invalidateSession("输入目标已失效")
        super.onFinishInput()
    }

    /** Hides undo/redo/edit controls once none of the dictated text remains before the cursor. */
    private fun invalidateDictationResultIfTextChanged() {
        val text = lastDictationText ?: return
        if (dictationTextUndone) return
        val connection = currentInputConnection ?: return
        val beforeCursor = connection.getTextBeforeCursor(text.length, 0) ?: return
        if (DictationSpan.hasRemainingPrefix(beforeCursor, text)) return
        lastDictationText = null
        updateDictationResultControls()
    }

    override fun onUpdateSelection(
        oldSelStart: Int,
        oldSelEnd: Int,
        newSelStart: Int,
        newSelEnd: Int,
        candidatesStart: Int,
        candidatesEnd: Int,
    ) {
        super.onUpdateSelection(oldSelStart, oldSelEnd, newSelStart, newSelEnd, candidatesStart, candidatesEnd)
        if (draftEdit == null) invalidateEnglishAutoTextSelection(newSelStart, newSelEnd)
        if (newSelStart < 0 || newSelStart != newSelEnd) return
        invalidateDictationResultIfTextChanged()
        if (newSelStart == 0) clearCandidatesIfFieldEmptied()
        updateAutoShift()
    }

    /** Drops stale candidates and stroke composition if the host field became empty. */
    private fun clearCandidatesIfFieldEmptied() {
        if (draftEdit != null) return
        val connection = currentInputConnection ?: return
        val before = connection.getTextBeforeCursor(1, 0) ?: return
        val after = connection.getTextAfterCursor(1, 0) ?: return
        if (before.isNotEmpty() || after.isNotEmpty()) return
        strokeController.clearAfterFieldEmptied()
        rimePinyinController.resetAssociationContext()
        if (inputMode != InputMode.ENGLISH) return
        if (latinInputMode == LatinInputMode.PINYIN) {
            if (rimePinyinController.isEmpty()) renderPinyinCandidates(emptyList())
        } else if (englishComposingWord.isNotEmpty()) {
            englishComposingWord.clear()
            updateEnglishCandidates()
        }
    }

    internal fun toggleDictation(initialCloud: Boolean = false) {
        if (processing) return
        if (recording && quickNoteArmed) {
            quickNoteDictation()
            return
        }
        if (recording) {
            recording = false
            processing = true
            setState("thinking", "正在思考")
            stopImeSession()
        } else {
            if (hasForeignVoiceActivity()) { renderVoiceUi(); return }
            if (nativeProducerBridge != null) {
                updateProducerTarget(currentInputEditorInfo)
                if (!producerBinding.canCapture()) {
                    updateStatus(ui("输入目标未就绪或受保护，禁止听写", "Input target unavailable or protected; dictation disabled"))
                    return
                }
            }
        if (isSensitiveField(currentInputEditorInfo)) {
            updateStatus("敏感字段，禁止听写")
            return
        }
        microphoneGranted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        if (!microphoneGranted) {
            updateStatus("请先授予麦克风权限")
            return
        }
            if (!isBackendReady()) {
                if (!awaitingBackendReadyRecheck) {
                    backendRecheckStartedAtMs = android.os.SystemClock.elapsedRealtime()
                    android.util.Log.w("OpenLessImeService", "backend not ready at mic tap; starting recovery watch")
                    OpenLessProcessRestartStats(this, "mictap").recordStart()
                }
                setState("error", ui("服务尚未就绪", "Service not ready yet"))
                voiceLinkWarning?.text = ui("服务尚未就绪，点击重启应用", "Service not ready — tap to restart the app")
                voiceLinkWarning?.visibility = View.VISIBLE
                ensureBackendReady()
                scheduleBackendReadyRecheck()
                return
            }
            if (draftSubmitting) {
                draftSubmitting = false
                showDraftMessage(ui("新的听写已开始", "New dictation started"), isError = false)
            }
            recording = true
            processing = false
            rawModeArmed = false
            quickNoteArmed = false
            cloudNoteArmed = false
            recordingStartedAtMs = android.os.SystemClock.elapsedRealtime()
            latestVoiceLevel = 0f
            maxObservedLevelThisSession = 0f
            voiceLinkWarning?.visibility = View.GONE
            performKeyHaptic()
            lastDictationText = null
            setState("speaking", "再次点击结束 · 下划取消")
            imeRequestId = 0L
            imeSessionId = null
            cloudNoteArmed = initialCloud
            imeRequestId = nextImeRequest.incrementAndGet()
            activeImeOwner = ImeRequestOwner(sessionEpoch, imeRequestId)
            activeImeOwner?.let(imeFrameGate::begin)
            typingVoiceOwner = null
            imeStopRequested = false
            imeCaptureEnded = false
            externalRecording = false
            externalProcessing = false
            externalVoiceSessionId = null
            pendingImeStop = false
            if (!sendImeCommand("start", captureCursorContext())) {
                recording = false
                processing = false
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                updateStatus(currentMessage)
            } else updateStatus(currentMessage)
        }
    }

    private fun cancelDictation() {
        recording = false
        processing = false
        rawModeArmed = false
        quickNoteArmed = false
        cloudNoteArmed = false
        cloudNoteSubmitting = false
        invalidateSession("已取消")
        setState("cancelled", ui("已取消", "Cancelled"))
        cancelImeSession()
    }

    private fun quickNoteDictation() {
        recording = false
        processing = true
        setState("thinking", ui("正在保存笔记", "Saving note"))
        stopImeSession()
    }

    private fun isBackendReady(): Boolean = try {
        OpenLessNative.requireBackendContract()
        OpenLessNative.nativeHasRegisteredActivityContext()
    } catch (error: Throwable) {
        false
    }

    /** Periodic heartbeat checking backend readiness and triggering warmup if needed. */
    private fun runBackendHeartbeatCheck() {
        val ready = isBackendReady()
        backendLinkHealthy = ready
        lastHeartbeatElapsedRealtime = android.os.SystemClock.elapsedRealtime()
        lastHeartbeatReady = ready
        updateBackendLinkIndicator()
        if (!ready) {
            OpenLessProcessRestartStats(this, "heartbeat").recordStart()
            ensureBackendReady()
        } else {
            refreshAsrRoute()
        }
    }

    /** Updates the header status dot color from voice state, ASR route, and heartbeat health. */
    private fun updateBackendLinkIndicator() {
        val uiState = voiceUiState()
        val displayCapture = uiState.phase == ImeVoicePhase.RECORDING || uiState.phase == ImeVoicePhase.STARTING
        val displayProcessing = uiState.phase == ImeVoicePhase.PROCESSING || uiState.phase == ImeVoicePhase.SUBMITTING
        val armedAccent = if (hasForeignVoiceActivity()) null else armedAccentColor()
        val color = when {
            (displayCapture || displayProcessing) && armedAccent != null -> armedAccent
            displayCapture -> LINK_COLOR_RECORDING
            displayProcessing -> LINK_COLOR_PROCESSING
            !backendLinkHealthy -> LINK_COLOR_ISSUE
            asrRoute == "localRaw" || (asrRoute == "local" && !networkAvailable) -> LINK_COLOR_READY_LOCAL_RAW
            asrRoute == "local" -> LINK_COLOR_READY_LOCAL
            asrRoute == "unavailable" -> LINK_COLOR_ISSUE
            else -> LINK_COLOR_READY
        }
        val ready = color == LINK_COLOR_READY || color == LINK_COLOR_READY_LOCAL || color == LINK_COLOR_READY_LOCAL_RAW
        keyboardHeader?.renderLink(color, ready)
    }

    /** Queries native ASR route off-thread and updates the status indicator. */
    private fun refreshAsrRoute() {
        if (!asrRouteRefreshing.compareAndSet(false, true)) return
        Thread {
            val route = runCatching { OpenLessNative.nativeAsrRoute() }.getOrNull() ?: "unavailable"
            val online = hasValidatedNetwork()
            backendHeartbeatHandler.post {
                asrRouteRefreshing.set(false)
                if (route != asrRoute || online != networkAvailable) {
                    asrRoute = route
                    networkAvailable = online
                    updateBackendLinkIndicator()
                }
            }
        }.apply { name = "openless-asr-route" }.start()
    }

    private fun hasValidatedNetwork(): Boolean = runCatching {
        val connectivity = getSystemService(android.net.ConnectivityManager::class.java) ?: return@runCatching true
        val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return@runCatching false
        capabilities.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
            capabilities.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED)
    }.getOrDefault(true)

    private var awaitingBackendReadyRecheck = false

    private var backendRecheckStartedAtMs = 0L

    /** Polls isBackendReady() at ~1s intervals up to ~60s until recovery. */
    private fun scheduleBackendReadyRecheck(attempt: Int = 0) {
        if (attempt == 0) {
            if (awaitingBackendReadyRecheck) return
            awaitingBackendReadyRecheck = true
        }
        if (isBackendReady()) {
            awaitingBackendReadyRecheck = false
            val elapsedMs = android.os.SystemClock.elapsedRealtime() - backendRecheckStartedAtMs
            android.util.Log.i("OpenLessImeService", "backend recovered after ${elapsedMs}ms (attempt=$attempt)")
            voiceLinkWarning?.visibility = View.GONE
            setState("idle", ui("点击开始说话", "Tap to speak"))
            return
        }
        if (attempt >= 60) {
            awaitingBackendReadyRecheck = false
            val elapsedMs = android.os.SystemClock.elapsedRealtime() - backendRecheckStartedAtMs
            android.util.Log.w("OpenLessImeService", "backend still not ready after ${elapsedMs}ms; giving up recheck loop")
            return
        }
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            scheduleBackendReadyRecheck(attempt + 1)
        }, 1000L)
    }

    private fun String?.orDefault(fallback: String): String = this?.takeIf { it.isNotBlank() } ?: fallback

    override fun onCapsuleStateChanged(state: String, message: String?, level: Float) {
        onCapsuleStateChangedWithSession(state, message, level, null)
    }

    override fun onCapsuleStateChangedWithSession(state: String, message: String?, level: Float, sessionId: String?) {
        val frame = ImeCapsuleFrame(sessionId?.takeUnless { it.isBlank() }, state, message, level)
        when (imeFrameGate.accept(frame)) {
            ImeFrameDisposition.OWNED -> {
                if (!ownsImeRequest()) return
                externalRecording = false
                externalProcessing = false
                externalVoiceSessionId = null
                applyOwnedCapsuleFrame(frame)
            }
            ImeFrameDisposition.EXTERNAL -> {
                when (state) {
                    "recording" -> { externalRecording = true; externalProcessing = false; externalVoiceSessionId = frame.sessionId }
                    "transcribing", "polishing" -> { externalRecording = false; externalProcessing = true; externalVoiceSessionId = frame.sessionId }
                    "idle", "done", "cancelled", "error" -> {
                        if (frame.sessionId == null || externalVoiceSessionId == null || frame.sessionId == externalVoiceSessionId) {
                            externalRecording = false
                            externalProcessing = false
                            externalVoiceSessionId = null
                        }
                        if (state != "idle") frame.sessionId?.let(imeFrameGate::retire)
                    }
                }
                renderVoiceUi()
            }
            ImeFrameDisposition.BUFFERED, ImeFrameDisposition.FOREIGN,
            ImeFrameDisposition.UNIDENTIFIED, ImeFrameDisposition.STALE -> Unit
        }
    }

    private fun applyOwnedCapsuleFrame(frame: ImeCapsuleFrame) {
        val state = frame.state
        val message = frame.message
        val level = frame.level
        when (ImeVoiceFramePolicy.resolve(true, imeCaptureEnded, state, imeStopRequested)) {
            ImeVoiceFrameAction.EXTERNAL -> return
            ImeVoiceFrameAction.IGNORE -> return
            ImeVoiceFrameAction.RECORDING -> {
                latestVoiceLevel = level
                recording = true
                processing = false
                maxObservedLevelThisSession = maxOf(maxObservedLevelThisSession, if (level.isFinite()) level else 0f)
                val elapsedMs = android.os.SystemClock.elapsedRealtime() - recordingStartedAtMs
                if (maxObservedLevelThisSession >= SILENCE_LEVEL_THRESHOLD) voiceLinkWarning?.visibility = View.GONE
                else if (elapsedMs > SILENCE_CHECK_DELAY_MS) {
                    voiceLinkWarning?.text = ui("检测到麦克风无声音，点击重启应用", "No mic audio detected — tap to restart the app")
                    voiceLinkWarning?.visibility = View.VISIBLE
                }
                setState("speaking", "再次点击结束 · 下划取消")
            }
            ImeVoiceFrameAction.PROCESSING -> {
                if (recording) performKeyHaptic()
                imeCaptureEnded = true
                recording = false
                processing = true
                setState("thinking", "正在思考")
            }
            ImeVoiceFrameAction.WAIT_RESULT -> {
                imeCaptureEnded = true
                recording = false
                processing = true
                setState("thinking", ui("正在完成听写", "Finishing dictation"))
            }
            ImeVoiceFrameAction.EXTERNALLY_COMPLETED -> {
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                typingVoiceOwner = null
                recording = false
                processing = false
                imeCaptureEnded = true
                setState("error", ui("听写已由其他入口结束，本输入法未收到文字；请检查历史或重试", "Dictation ended elsewhere; this keyboard received no text. Check history or retry"))
            }
            ImeVoiceFrameAction.CANCELLED -> {
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                typingVoiceOwner = null
                recording = false
                processing = false
                setState("cancelled", message.orDefault("已取消"))
            }
            ImeVoiceFrameAction.ERROR -> {
                recording = false
                imeCaptureEnded = true
                if (imeStopRequested) {
                    processing = true
                    setState("thinking", message.orDefault("正在确认听写结果"))
                } else {
                    imeFrameGate.finish(activeImeOwner)
                    activeImeOwner = null
                    typingVoiceOwner = null
                    processing = false
                    setState("error", message.orDefault("识别失败"))
                }
            }
        }
        renderVoiceUi(pushAudio = true)
    }

    private fun invalidateSession(message: String) {
        sessionEpoch++
        updateStatus(message)
    }

    internal fun isSensitiveField(attribute: EditorInfo?): Boolean {
        val inputType = attribute?.inputType ?: return false
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        return (inputType and InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_NUMBER ||
            variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
            variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD ||
            variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
    }

    private fun updateStatus(message: String) {
        currentMessage = message
        renderVoiceUi()
    }

    private fun renderVoiceUi(pushAudio: Boolean = false) {
        val snapshot = voiceUiState()
        val foreign = hasForeignVoiceActivity()
        val capture = !foreign && snapshot.phase == ImeVoicePhase.RECORDING
        val busy = foreign || snapshot.phase in listOf(ImeVoicePhase.STARTING, ImeVoicePhase.PROCESSING, ImeVoicePhase.SUBMITTING)
        val caption = when {
            foreign -> ui("听写服务正忙，请在发起听写的入口结束", "Dictation is busy; finish it in the entry that started it")
            snapshot.phase == ImeVoicePhase.STARTING -> ui("正在准备录音", "Preparing recording")
            !snapshot.canStart && !snapshot.editorLocked && isSensitiveField(currentInputEditorInfo) -> ui("敏感字段，已禁用听写", "Dictation disabled in this field")
            !snapshot.canStart && !snapshot.editorLocked && !microphoneGranted -> ui("需要麦克风权限，请打开设置", "Microphone permission required; open settings")
            else -> snapshot.message
        }
        status?.text = caption
        status?.setTextColor(recordingAccentColor())
        voiceRawHint?.text = rawModeHintText()
        voiceRawHint?.setTextColor(rawModeHintColor())
        voiceRawHint?.visibility = if (!foreign && rawModeHintVisible()) View.VISIBLE else View.GONE
        voiceButton?.isEnabled = snapshot.canStart || (ownsImeRequest() && recording)
        voiceButton?.isRecording = capture
        voiceButton?.isProcessing = busy
        voiceButton?.rawModeActive = snapshot.mode == ImeVoiceMode.RAW
        voiceButton?.quickNoteActive = snapshot.mode == ImeVoiceMode.QUICK_NOTE
        voiceButton?.cloudNoteActive = snapshot.mode == ImeVoiceMode.CLOUD_NOTE
        if (pushAudio) voiceButton?.audioLevel = snapshot.audioLevel
        voicePanel?.renderAvailability(capture, busy, snapshot.canCancel, snapshot.canStart || (ownsImeRequest() && recording))
        clipboardPanel?.setBlocked(snapshot.editorLocked)
        strokeController.setInteractionBlocked(snapshot.editorLocked)
        voiceButton?.contentDescription = when {
            foreign -> ui("其他入口正在听写", "Another entry is dictating")
            snapshot.phase == ImeVoicePhase.STARTING -> ui("正在准备录音，点击结束", "Preparing recording; tap to finish")
            ownsImeRequest() && recording -> ui("结束听写", "Finish dictation")
            snapshot.canStart -> ui("开始听写", "Start dictation")
            else -> caption
        }
        typingPanel?.renderVoice(
            caption, capture, busy, if (pushAudio) snapshot.audioLevel else null,
            snapshot.canCancel && typingVoiceOwner?.matches(sessionEpoch, imeRequestId) == true,
        )
        updateDictationResultControls()
        updateBackendLinkIndicator()
    }

    /** Returns the gesture discoverability hint when idle or the armed-mode confirmation. */
    private fun rawModeHintText(): String {
        return when {
            dictationInProgress() && rawModeArmed -> ui("原样转写", "Raw Mode")
            dictationInProgress() && quickNoteArmed -> ui("速记模式", "Quick notes")
            dictationInProgress() && cloudNoteArmed && cloudNoteReviewArmed -> ui("云笔记 · 发送前编辑", "Cloud notes · edit before sending")
            state == "speaking" && cloudNoteArmed -> ui("云笔记 · 上划编辑后发送", "Cloud notes · swipe up to edit first")
            dictationInProgress() && (cloudNoteArmed || cloudNoteSubmitting) -> ui("云笔记", "Cloud notes")
            else -> ui("上划RAW · 左划速记 · 右划云笔记", "Up: Raw · Left: Quick notes · Right: Cloud notes")
        }
    }

    private fun rawModeHintColor(): Int {
        val armedAccent = if (dictationInProgress()) armedAccentColor() else null
        return armedAccent ?: Color.argb((0.8f * 255).toInt(), 0xB0, 0xB0, 0xB0)
    }

    private fun rawModeHintVisible(): Boolean {
        return !(dictationInProgress() && armedAccentColor() == null)
    }

    private fun submitCloudNoteText(
        text: String,
        destination: Pair<String, String>?,
        requestId: Long,
        onFinished: ((success: Boolean, message: String) -> Unit)? = null,
    ) {
        if (text.isBlank()) {
            recording = false
            processing = false
            setState("error", "没有识别到文字")
            onFinished?.invoke(false, "没有识别到文字")
            return
        }
        val (url, token) = destination ?: ("" to "")
        recording = false
        processing = false
        if (url.isEmpty() || token.isEmpty()) {
            val message = reportCloudNoteFailure(requestId, text, CloudNoteFailure.MissingDestination)
            onFinished?.invoke(false, message)
            return
        }
        cloudNoteSubmitting = true
        setState("thinking", "正在提交云笔记")
        Thread {
            val mainHandler = android.os.Handler(Looper.getMainLooper())
            var connection: java.net.HttpURLConnection? = null
            try {
                val body = org.json.JSONObject().apply {
                    put("token", token)
                    put("content", text)
                    put("client", "input_method")
                }.toString()
                connection = (java.net.URL(url).openConnection() as java.net.HttpURLConnection).apply {
                    requestMethod = "POST"
                    setRequestProperty("Content-Type", "application/json; charset=utf-8")
                    doOutput = true
                    connectTimeout = 8000
                    readTimeout = 8000
                }
                connection.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
                val code = connection.responseCode
                mainHandler.post {
                    val success = code in 200..299
                    val message = if (success) {
                        if (requestId == imeRequestId) {
                            setState("done", "已提交云笔记", QUICK_NOTE_CONFIRMATION_DELAY_MS)
                        }
                        "已提交云笔记"
                    } else {
                        reportCloudNoteFailure(requestId, text, CloudNoteFailure.Http, code)
                    }
                    onFinished?.invoke(success, message)
                }
            } catch (error: Throwable) {
                android.util.Log.w("OpenLessImeService", "cloud note webhook submit failed: ${error.javaClass.simpleName}")
                mainHandler.post {
                    val message = reportCloudNoteFailure(requestId, text, CloudNoteFailure.Network)
                    onFinished?.invoke(false, message)
                }
            } finally { connection?.disconnect() }
        }.start()
    }

    /** Saves a failed cloud-note transcript to clipboard history and notifies the user. */
    private fun reportCloudNoteFailure(
        requestId: Long,
        text: String,
        failure: CloudNoteFailure,
        httpCode: Int = 0,
    ): String {
        val retained = cloudNoteShouldRetain(text)
        val persisted = retained && OpenLessClipboardHistory.recordCopy(this, text)
        val (messageZh, messageEn) = cloudNoteFailureMessage(
            cloudNoteFailureDetail(failure, httpCode),
            retained,
            persisted,
        )
        val message = ui(messageZh, messageEn)
        if (requestId == imeRequestId) {
            setState("error", message)
        } else {
            OpenLessNativeNotice.makeText(this, message, Toast.LENGTH_LONG).show()
        }
        return message
    }

    private enum class DraftPurpose {
        CLOUD_NOTE,
        DICTATION_EDIT,
    }

    /** Single EditText instance reparented across panel rebuilds while the draft bar is open. */
    private var draftEdit: android.widget.EditText? = null
    private var draftConnection: android.view.inputmethod.InputConnection? = null
    private var draftPurpose = DraftPurpose.CLOUD_NOTE
    private var draftCloudDestination: Pair<String, String>? = null
    private var draftOriginalText: String? = null
    private var draftReplacesWholeResult = false
    private var draftOriginalHostStart: Int? = null
    private var draftRestoreDictationText: String? = null
    private var draftRestoreDictationUndone = false
    private var draftSubmitting = false
    private var draftMessage: String? = null
    private var draftMessageIsError = false
    private var draftToken = 0L

    /** Routes input edits to the draft box while open, otherwise to the host field. */
    override fun getCurrentInputConnection(): android.view.inputmethod.InputConnection? {
        val edit = draftEdit ?: return super.getCurrentInputConnection()
        draftConnection?.let { return it }
        val base = edit.onCreateInputConnection(EditorInfo()) ?: return null
        return DraftConnection(base, edit).also { draftConnection = it }
    }

    private fun hostInputConnection(): android.view.inputmethod.InputConnection? = super.getCurrentInputConnection()

    private fun resetEditingStateForTargetChange() {
        clearEnglishAutoText()
        englishComposingWord.clear()
        englishCandidateQueryEpoch++
        clearPinyinComposingInEditor()
        rimePinyinController.clear()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForModeSwitch()
        clipboardSelectionMode = false
        clipboardSelectionAnchor = -1
        clipboardSelectionActive = -1
        lastDictationText = null
        dictationTextUndone = false
    }

    private fun openDraft(purpose: DraftPurpose, text: String) {
        resetEditingStateForTargetChange()
        draftToken++
        draftPurpose = purpose
        draftSubmitting = false
        draftMessage = null
        draftMessageIsError = false
        draftConnection = null
        draftEdit = object : android.widget.EditText(this) {
            override fun onSelectionChanged(selStart: Int, selEnd: Int) {
                super.onSelectionChanged(selStart, selEnd)
                invalidateEnglishAutoTextSelection(selStart, selEnd)
            }
        }.apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setSingleLine(false)
            minLines = 2
            maxLines = 4
            gravity = android.view.Gravity.TOP or android.view.Gravity.START
            textSize = 16f
            isVerticalScrollBarEnabled = true
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            showSoftInputOnFocus = false
            isLongClickable = false
            setOnLongClickListener { true }
            val noActionMode = object : android.view.ActionMode.Callback {
                override fun onCreateActionMode(mode: android.view.ActionMode?, menu: android.view.Menu?) = false
                override fun onPrepareActionMode(mode: android.view.ActionMode?, menu: android.view.Menu?) = false
                override fun onActionItemClicked(mode: android.view.ActionMode?, item: android.view.MenuItem?) = false
                override fun onDestroyActionMode(mode: android.view.ActionMode?) = Unit
            }
            customSelectionActionModeCallback = noActionMode
            customInsertionActionModeCallback = noActionMode
            setText(text)
            setSelection(this.text.length)
        }
        refreshInputView()
    }

    private fun openCloudNoteDraft(text: String, destination: Pair<String, String>?) {
        recording = false
        processing = false
        if (text.isBlank()) {
            setState("error", "没有识别到文字")
            return
        }
        val existing = draftEdit
        if (existing != null) {
            val editable = existing.text
            val start = existing.selectionStart.coerceAtLeast(0)
            val end = existing.selectionEnd.coerceAtLeast(0)
            editable.replace(minOf(start, end), maxOf(start, end), text)
            if (draftPurpose == DraftPurpose.CLOUD_NOTE) draftCloudDestination = destination
            showDraftMessage(null, isError = false)
        } else {
            openDraft(DraftPurpose.CLOUD_NOTE, text)
            draftCloudDestination = destination
        }
        if (draftPurpose == DraftPurpose.CLOUD_NOTE) {
            setState("done", ui("请确认云笔记草稿", "Review the cloud note draft"))
        } else {
            setState("done", "已上屏")
        }
    }

    private fun confirmDraft() {
        val edit = draftEdit ?: return
        if (draftSubmitting) return
        if (recording || processing) {
            showDraftMessage(ui("请先结束当前听写", "Finish the current dictation first"), isError = true)
            return
        }
        currentInputConnection?.finishComposingText()
        dropPinyinComposingState()
        val text = edit.text.toString()
        if (text.isBlank()) {
            showDraftMessage(ui("内容为空，无法确认", "Nothing to confirm"), isError = true)
            return
        }
        when (draftPurpose) {
            DraftPurpose.CLOUD_NOTE -> submitCloudNoteDraft(text)
            DraftPurpose.DICTATION_EDIT -> applyDictationEditDraft(text)
        }
    }

    private fun submitCloudNoteDraft(text: String) {
        draftSubmitting = true
        showDraftMessage(displayStatus("正在提交云笔记"), isError = false)
        val token = draftToken
        val submissionRequestId = imeRequestId
        submitCloudNoteText(text, draftCloudDestination, submissionRequestId) { success, message ->
            if (token != draftToken || submissionRequestId != imeRequestId) return@submitCloudNoteText
            draftSubmitting = false
            if (success) {
                val unchanged = draftEdit?.text?.toString() == text
                if (recording || processing || !unchanged) {
                    showDraftMessage(displayStatus(message), isError = false)
                } else {
                    closeDraft()
                    if (inputMode != InputMode.VOICE) OpenLessNativeNotice.makeText(this, displayStatus(message), Toast.LENGTH_SHORT).show()
                }
            } else {
                showDraftMessage(
                    if (englishUi && message.startsWith("云笔记提交失败")) "Cloud notes submit failed" else displayStatus(message),
                    isError = true,
                )
            }
        }
    }

    private fun hostCaretOffset(host: android.view.inputmethod.InputConnection): Int? {
        val extracted = host.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0) ?: return null
        if (extracted.selectionStart < 0 || extracted.selectionEnd < 0) return null
        return extracted.startOffset + minOf(extracted.selectionStart, extracted.selectionEnd)
    }

    /** Replaces [original] with [text] in the host field using [ImeDraftReplacement]. */
    private fun replaceInHost(
        host: android.view.inputmethod.InputConnection,
        original: String,
        text: String,
        hintStart: Int?,
    ): Boolean {
        val selected = host.getSelectedText(0)?.toString().orEmpty()
        val reach = HOST_SEARCH_REACH + original.length
        val before = host.getTextBeforeCursor(reach, 0)?.toString() ?: return false
        val after = host.getTextAfterCursor(reach, 0)?.toString().orEmpty()
        val plan = ImeDraftReplacement.plan(original, before, selected, after, hostCaretOffset(host), hintStart)
            ?: return false
        host.beginBatchEdit()
        val replaced = when (plan) {
            ImeDraftReplacement.ReplaceSelection -> host.commitText(text, 1)
            is ImeDraftReplacement.SelectRange -> host.setSelection(plan.start, plan.end) && host.commitText(text, 1)
            is ImeDraftReplacement.DeleteAroundCaret ->
                host.deleteSurroundingText(plan.before, plan.after) && host.commitText(text, 1)
        }
        host.endBatchEdit()
        return replaced
    }

    private fun applyDictationEditDraft(text: String) {
        val original = draftOriginalText
        val host = hostInputConnection()
        if (original == null || host == null) {
            showDraftMessage(displayStatus("输入连接已失效"), isError = true)
            return
        }
        val replacesWhole = draftReplacesWholeResult
        if (!replaceInHost(host, original, text, draftOriginalHostStart)) {
            showDraftMessage(ui("找不到原文，无法替换", "The original text is gone"), isError = true)
            return
        }
        closeDraft()
        lastDictationText = if (replacesWhole) text else null
        lastDictationEpoch = sessionEpoch
        dictationTextUndone = false
        setState("done", "已上屏")
        updateDictationResultControls()
    }

    private fun discardDraft() {
        if (draftEdit == null || draftSubmitting) return
        val purpose = draftPurpose
        val restoreText = draftRestoreDictationText
        val restoreUndone = draftRestoreDictationUndone
        if (recording || processing) cancelDictation()
        closeDraft()
        if (purpose == DraftPurpose.CLOUD_NOTE) {
            setState("done", ui("已丢弃云笔记草稿", "Cloud note draft discarded"))
            return
        }
        lastDictationText = restoreText
        lastDictationEpoch = sessionEpoch
        dictationTextUndone = restoreUndone
        setState("idle", "点击开始说话")
        updateDictationResultControls()
    }

    private fun closeDraft() {
        if (draftEdit == null) return
        clearPinyinComposingInEditor()
        draftToken++
        draftEdit = null
        draftConnection = null
        draftPurpose = DraftPurpose.CLOUD_NOTE
        draftCloudDestination = null
        draftOriginalText = null
        draftReplacesWholeResult = false
        draftOriginalHostStart = null
        draftRestoreDictationText = null
        draftRestoreDictationUndone = false
        draftSubmitting = false
        draftMessage = null
        draftMessageIsError = false
        draftBar?.cancelInteractions()
        draftBar = null
        resetEditingStateForTargetChange()
        refreshInputView()
    }

    private fun showDraftMessage(message: String?, isError: Boolean) {
        draftMessage = message
        draftMessageIsError = isError
        updateDraftControls()
    }

    private fun updateDraftControls() {
        val message = draftMessage ?: when (draftPurpose) {
            DraftPurpose.CLOUD_NOTE -> ui("云笔记草稿", "Cloud note draft")
            DraftPurpose.DICTATION_EDIT -> ui("编辑后替换原文", "Edit, then replace")
        }
        draftBar?.render(
            message, draftMessage != null && draftMessageIsError, draftSubmitting,
            if (draftPurpose == DraftPurpose.CLOUD_NOTE) keyboardPalette().error else keyboardPalette().accent,
        )
    }

    private fun buildDraftBar(): ImeDraftBar? {
        val edit = draftEdit ?: return null
        return ImeDraftBar(
            this, keyboardPalette(), edit,
            onCancel = ::discardDraft,
            onConfirm = ::confirmDraft,
            onFeedback = ::performKeyHaptic,
        ).also { bar ->
            draftBar = bar
            bar.cancel.text = ui("取消", "Cancel")
            bar.cancel.contentDescription = ui("取消草稿", "Cancel draft")
            bar.confirm.text = ui("确认", "Confirm")
            bar.confirm.contentDescription = ui("确认草稿", "Confirm draft")
            updateDraftControls()
        }
    }

    private fun commitImeText(text: String) {
        if (text.isBlank()) {
            recording = false
            processing = false
            setState("error", "没有识别到文字")
            return
        }
        val connection = currentInputConnection
        if (connection == null || !connection.commitText(text, 1)) {
            recording = false
            processing = false
            setState("error", "输入连接已失效")
            return
        }
        recording = false
        processing = false
        lastDictationText = text
        lastDictationEpoch = sessionEpoch
        dictationTextUndone = false
        setState("done", "已上屏")
    }

    private fun updateDictationResultControls() {
        val visible = inputMode == InputMode.VOICE && lastDictationText != null
        dictationResultRow?.visibility = if (visible) View.VISIBLE else View.GONE
        editResultButton?.visibility = if (draftEdit == null) View.VISIBLE else View.INVISIBLE
        undoRedoButton?.text = if (dictationTextUndone) "↻" else "✕"
        undoRedoButton?.contentDescription = if (dictationTextUndone) {
            ui("重做本次听写结果", "Redo this dictation")
        } else {
            ui("撤销本次听写结果", "Undo this dictation")
        }
    }

    private fun requireCollapsedDictationCursor(
        connection: android.view.inputmethod.InputConnection,
        selectionMessage: String,
    ): Boolean {
        val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0)
        val length = extracted?.text?.length ?: -1
        if (extracted == null || extracted.selectionStart !in 0..length || extracted.selectionEnd !in 0..length) {
            setState("error", ui("无法确认光标位置，未修改文字", "Cannot verify cursor position; text unchanged"))
            return false
        }
        if (extracted.selectionStart != extracted.selectionEnd) {
            setState("error", selectionMessage)
            return false
        }
        return true
    }

    private fun toggleUndoRedoDictation() {
        val text = lastDictationText ?: return
        if (sessionEpoch != lastDictationEpoch) return
        val connection = currentInputConnection ?: return
        if (!requireCollapsedDictationCursor(connection, ui("请先取消选区，再撤销/重做", "Clear the selection before undo/redo"))) return
        if (!dictationTextUndone) {
            val beforeCursor = connection.getTextBeforeCursor(text.length, 0)
            if (beforeCursor == null) {
                setState("error", ui("无法读取原文，未撤销", "Cannot read original text; undo cancelled"))
                return
            }
            if (!DictationSpan.matchesBeforeCursor(beforeCursor, text)) {
                lastDictationText = null
                updateDictationResultControls()
                return
            }
            dictationTextUndone = true
            if (!connection.deleteSurroundingText(text.length, 0)) {
                dictationTextUndone = false
                return
            }
            updateStatus("已撤销")
            scheduleRevertToIdle()
        } else {
            if (!connection.commitText(text, 1)) return
            dictationTextUndone = false
            updateStatus("已上屏")
            scheduleRevertToIdle()
        }
    }

    /** Opens the draft bar for editing the host selection or last dictation result. */
    private fun openDictationEditDraft(requireSelection: Boolean) {
        if (draftEdit != null || recording || processing) return
        val connection = currentInputConnection ?: return
        val selected = connection.getSelectedText(0)?.toString()?.takeIf { it.isNotEmpty() }
        val resultIntact = sessionEpoch == lastDictationEpoch && !dictationTextUndone
        val original = when {
            selected != null -> selected
            requireSelection -> {
                OpenLessNativeNotice.makeText(this, ui("请先选中字词", "Please select word"), Toast.LENGTH_SHORT).show()
                return
            }
            else -> lastDictationText?.takeIf { resultIntact } ?: return
        }
        val restoreText = lastDictationText?.takeIf { sessionEpoch == lastDictationEpoch }
        val restoreUndone = restoreText != null && dictationTextUndone
        val caret = hostCaretOffset(connection)
        val originalStart = when {
            caret == null -> null
            selected != null -> caret
            connection.getTextBeforeCursor(original.length, 0)?.toString() == original -> caret - original.length
            else -> null
        }
        openDraft(DraftPurpose.DICTATION_EDIT, original)
        draftOriginalText = original
        draftReplacesWholeResult = selected == null
        draftOriginalHostStart = originalStart
        draftRestoreDictationText = restoreText
        draftRestoreDictationUndone = restoreUndone
    }

    private fun setState(nextState: String, message: String, revertDelayMs: Long = DONE_TO_IDLE_DELAY_MS) {
        state = nextState
        if (nextState != "done") ++statusRevertToken
        if (nextState != "thinking") cloudNoteSubmitting = false
        updateStatus(message)
        if (nextState == "done" || nextState == "cancelled") scheduleRevertToIdle(revertDelayMs)
    }

    /** Schedules a delayed revert of transient confirmation status back to idle. */
    private fun scheduleRevertToIdle(delayMs: Long = DONE_TO_IDLE_DELAY_MS) {
        val epoch = sessionEpoch
        val token = ++statusRevertToken
        android.os.Handler(Looper.getMainLooper()).postDelayed({
            if (sessionEpoch == epoch && statusRevertToken == token && !dictationEditingLocked()) {
                setState("idle", ui("点击开始说话", "Tap to speak"))
            }
        }, delayMs)
    }

    private fun displayStatus(message: String): String {
        if (!englishUi) return message
        return when (message) {
            "点击开始说话" -> "Tap to speak"
            "再次点击结束 · 下划取消" -> "Tap again to finish · Swipe down to cancel"
            "正在思考" -> "Thinking"
            "已完成", "已上屏" -> "Done"
            "笔记已记录" -> "Note saved"
            "正在提交云笔记" -> "Submitting"
            "已提交云笔记" -> "Cloud notes submitted"
            "请先在设置中填写云笔记的地址/Token" -> "Fill in the Cloud notes URL/token in settings first"
            "已取消" -> "Cancelled"
            "敏感字段，已禁用听写", "敏感字段，禁止听写", "敏感字段，禁止上屏" -> "Dictation disabled in this field"
            "请先授予麦克风权限" -> "Microphone permission required"
            "输入目标已失效", "输入连接已失效", "没有有效输入连接" -> "Tap a text field to continue"
            "没有识别到文字" -> "No speech recognized"
            "识别失败" -> "Recognition failed. Please try again."
            else -> if (message.any { it in '\u4e00'..'\u9fff' }) {
                when {
                    message.contains("失败") || state == "error" -> "Dictation failed. Please try again."
                    state == "thinking" -> "Thinking"
                    state == "speaking" -> "Tap again to finish"
                    state == "done" -> "Done"
                    else -> "Tap to speak"
                }
            } else message
        }
    }

    internal fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private fun startRuntimeService() {
        try {
            OpenLessRuntimeService.setImeRequested(this, true)
            ensureBackendReady()
        } catch (error: Throwable) {
            android.util.Log.w("OpenLessImeService", "failed to start IME runtime service", error)
        }
    }

    private fun hideKeyboardPanel() {
        requestHideSelf(0)
    }

    /** Relaunches the app and restarts this process to clear a wedged capture session. */
    private fun restartApp() {
        runCatching {
            packageManager.getLaunchIntentForPackage(packageName)?.let { launchIntent ->
                launchIntent.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK or android.content.Intent.FLAG_ACTIVITY_CLEAR_TASK)
                startActivity(launchIntent)
            }
        }
        android.os.Process.killProcess(android.os.Process.myPid())
    }

    private fun openKeyboardSettings() {
        requestHideSelf(0)
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            startActivity(
                android.content.Intent(this, OpenLessKeyboardSettingsActivity::class.java)
                    .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }, 180L)
    }

    private fun openSettings() {
        requestHideSelf(0)
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            OpenLessBackendWarmupActivity.openSettings(this)
        }, 180L)
    }

    private fun ensureBackendReady() = OpenLessBackendWarmupActivity.ensureBackendReady(this)

    private fun stopRuntimeService() {
        OpenLessRuntimeService.setImeRequested(this, false)
    }

    /** Outer IME wrapper stacking the key panel over a dynamic bottom raise spacer. */
    private class RaisedKeyboardHost(
        context: android.content.Context,
    ) : LinearLayout(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val preferredPanel = panelHeightPx(context)
            val preferredRaise = raiseHeightPx(context)
            val bound = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) {
                preferredPanel + preferredRaise
            } else View.MeasureSpec.getSize(heightMeasureSpec).coerceAtLeast(0)
            val panel = minOf(preferredPanel, bound)
            val raise = minOf(preferredRaise, (bound - panel).coerceAtLeast(0))
            if (childCount >= 1) {
                val keys = getChildAt(0)
                if (keys.layoutParams.height != panel) keys.layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, panel)
            }
            if (childCount >= 2) {
                val spacer = getChildAt(1)
                if (spacer.layoutParams.height != raise) spacer.layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, raise)
                spacer.visibility = if (raise > 0) View.VISIBLE else View.GONE
            }
            val exactHeightSpec = android.view.View.MeasureSpec.makeMeasureSpec(
                panel + raise,
                android.view.View.MeasureSpec.EXACTLY,
            )
            super.onMeasure(widthMeasureSpec, exactHeightSpec)
        }
    }

    /** InputConnection for the draft EditText translating key events directly into text edits. */
    private class DraftConnection(
        target: android.view.inputmethod.InputConnection,
        private val edit: android.widget.EditText,
    ) : android.view.inputmethod.InputConnectionWrapper(target, true) {
        override fun sendKeyEvent(event: android.view.KeyEvent): Boolean {
            if (event.action != android.view.KeyEvent.ACTION_DOWN) return true
            val text = edit.text
            val start = minOf(edit.selectionStart, edit.selectionEnd).coerceAtLeast(0)
            val end = maxOf(edit.selectionStart, edit.selectionEnd).coerceAtLeast(0)
            val layout = edit.layout
            when (event.keyCode) {
                android.view.KeyEvent.KEYCODE_ENTER, android.view.KeyEvent.KEYCODE_NUMPAD_ENTER -> commitText("\n", 1)
                android.view.KeyEvent.KEYCODE_DEL ->
                    if (start != end) commitText("", 1) else deleteSurroundingTextInCodePoints(1, 0)
                android.view.KeyEvent.KEYCODE_FORWARD_DEL ->
                    if (start != end) commitText("", 1) else deleteSurroundingTextInCodePoints(0, 1)
                android.view.KeyEvent.KEYCODE_DPAD_LEFT ->
                    if (layout != null) android.text.Selection.moveLeft(text, layout) else edit.setSelection((start - 1).coerceAtLeast(0))
                android.view.KeyEvent.KEYCODE_DPAD_RIGHT ->
                    if (layout != null) android.text.Selection.moveRight(text, layout) else edit.setSelection((end + 1).coerceAtMost(text.length))
                android.view.KeyEvent.KEYCODE_DPAD_UP -> if (layout != null) android.text.Selection.moveUp(text, layout)
                android.view.KeyEvent.KEYCODE_DPAD_DOWN -> if (layout != null) android.text.Selection.moveDown(text, layout)
                android.view.KeyEvent.KEYCODE_MOVE_HOME -> if (layout != null) android.text.Selection.moveToLeftEdge(text, layout)
                android.view.KeyEvent.KEYCODE_MOVE_END -> if (layout != null) android.text.Selection.moveToRightEdge(text, layout)
                else -> {
                    val codePoint = event.unicodeChar
                    if (codePoint != 0 && !Character.isISOControl(codePoint)) commitText(String(Character.toChars(codePoint)), 1)
                }
            }
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean = commitText("\n", 1)
    }

    companion object {
        private val nextImeRequest = java.util.concurrent.atomic.AtomicLong()
        const val PREF_KEYBOARD_HEIGHT_DP = "keyboard_height_dp"
        const val DEFAULT_KEYBOARD_HEIGHT_DP = 300
        const val MIN_KEYBOARD_HEIGHT_DP = 220
        const val MAX_KEYBOARD_HEIGHT_DP = 420
        const val PREF_KEYBOARD_RAISE_DP = "keyboard_raise_dp"
        const val DEFAULT_KEYBOARD_RAISE_DP = 0
        const val MIN_KEYBOARD_RAISE_DP = 0
        const val MAX_KEYBOARD_RAISE_DP = 120

        fun panelHeightDp(context: android.content.Context): Int {
            return context.getSharedPreferences("openless_ime_ui", android.content.Context.MODE_PRIVATE)
                .getInt(PREF_KEYBOARD_HEIGHT_DP, DEFAULT_KEYBOARD_HEIGHT_DP)
                .coerceIn(MIN_KEYBOARD_HEIGHT_DP, MAX_KEYBOARD_HEIGHT_DP)
        }

        fun panelHeightPx(context: android.content.Context): Int {
            return (panelHeightDp(context) * context.resources.displayMetrics.density).toInt()
        }

        fun raiseHeightDp(context: android.content.Context): Int {
            return context.getSharedPreferences("openless_ime_ui", android.content.Context.MODE_PRIVATE)
                .getInt(PREF_KEYBOARD_RAISE_DP, DEFAULT_KEYBOARD_RAISE_DP)
                .coerceIn(MIN_KEYBOARD_RAISE_DP, MAX_KEYBOARD_RAISE_DP)
        }

        fun raiseHeightPx(context: android.content.Context): Int {
            return (raiseHeightDp(context) * context.resources.displayMetrics.density).toInt()
        }

        private const val SILENCE_LEVEL_THRESHOLD = 0.02f
        private const val SILENCE_CHECK_DELAY_MS = 3000L
        private const val BACKEND_HEARTBEAT_INTERVAL_MS = 6000L
        private const val DONE_TO_IDLE_DELAY_MS = 2000L
        private const val QUICK_NOTE_CONFIRMATION_DELAY_MS = 1000L
        private const val ENGLISH_CANDIDATE_QUERY_LIMIT = 10
        private const val DOUBLE_SPACE_WINDOW_MS = 500L
        private val LINK_COLOR_READY = Color.rgb(134, 239, 172)
        private val LINK_COLOR_READY_LOCAL = Color.rgb(21, 128, 61)
        private val LINK_COLOR_READY_LOCAL_RAW = Color.rgb(241, 245, 249)
        private val LINK_COLOR_RECORDING = Color.rgb(244, 63, 94)
        private val LINK_COLOR_RECORDING_RAW = Color.rgb(249, 115, 22)
        private val LINK_COLOR_QUICK_NOTE = Color.rgb(34, 197, 94)
        private val LINK_COLOR_CLOUD_NOTE = Color.rgb(239, 68, 68)
        private const val HOST_SEARCH_REACH = 4000
        private val LINK_COLOR_PROCESSING = Color.rgb(56, 189, 248)
        private val LINK_COLOR_ISSUE = Color.rgb(250, 204, 21)
        private const val BACKEND_LINK_PULSE_DURATION_MS = 900L
        private const val BACKEND_LINK_READY_PULSE_DURATION_MS = 1800L

        @Volatile
        private var lastHeartbeatElapsedRealtime = 0L
        @Volatile
        private var lastHeartbeatReady: Boolean? = null

        fun backendDebugSnapshot(): String {
            val service = activeInstance?.get()
                ?: return "ime=none heartbeat=none"
            val heartbeat = lastHeartbeatReady?.let { if (it) "ready" else "not-ready" } ?: "none"
            val ageMs = if (lastHeartbeatElapsedRealtime == 0L) {
                -1L
            } else {
                (android.os.SystemClock.elapsedRealtime() - lastHeartbeatElapsedRealtime).coerceAtLeast(0L)
            }
            return "ime=present recording=${service.recording} processing=${service.processing} " +
                "backend=${heartbeat} ageMs=$ageMs indicator=${service.backendLinkIndicator != null}"
        }

        /** Excludes [view] from Android system edge gestures on API 29+. */
        fun excludeFromSystemGestures(view: View) {
            if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.Q) return
            view.addOnLayoutChangeListener { v, left, top, right, bottom, _, _, _, _ ->
                if (right > left && bottom > top) {
                    v.systemGestureExclusionRects = listOf(android.graphics.Rect(0, 0, right - left, bottom - top))
                }
            }
        }

        @Volatile
        private var activeInstance: java.lang.ref.WeakReference<OpenLessImeService>? = null

        fun isInputPanelCurrentlyShown(): Boolean {
            val service = activeInstance?.get() ?: return false
            return service.isInputViewShown
        }

        /** Re-opens the IME after warmup only if an input-wanting field is still focused. */
        fun requestInputPanelAfterWarmup(delayMs: Long = 260L) {
            val service = activeInstance?.get() ?: return
            android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
                if (activeInstance?.get() === service) {
                    val attribute = service.currentInputEditorInfo
                    if (attribute != null && attribute.inputType != InputType.TYPE_NULL) {
                        service.requestShowSelf(InputMethodManager.SHOW_IMPLICIT)
                    }
                }
            }, delayMs)
        }
    }
}
