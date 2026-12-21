package com.openless.app.mainui.capture

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Rect
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ProgressBar
import com.openless.app.mainui.components.*
import com.openless.app.mainui.screens.MainUiCopy

/** Native card; displays only actual port frames. No microphone, JNI, fake waveform or external insertion. */
class MainRecordingCard(
    context: Context,
    private val port: MainRecordingPort?,
    supported: Boolean,
    permissionGranted: Boolean,
    private val onStartGesture: () -> Unit,
    private val theme: MainUiTheme = MainUiTheme.from(context)
) : LinearLayout(context), AutoCloseable {
    private val copy = MainUiCopy()
    private val main = Handler(Looper.getMainLooper())
    private var supported = supported
    private var permissionGranted = permissionGranted
    private var permissionPending = false
    private var permissionMessage = ""
    // Only the default overview reserves the permission label for asynchronous feedback.
    private var copyFeedback: String? = null
    private var localError = ""
    private var closed = false
    private var generation = 0L
    private var state = MainRecordingState()
    private var pendingFrom: MainRecordingState? = null
    private var observer: AutoCloseable? = null
    private val title = MainUiViews.text(context, t("语音输入", "Voice input"), 20f, theme.text, true)
    private val status = MainUiViews.text(context, "", 14f, theme.secondaryText)
    private val permission = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val level = ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal).apply {
        max = 100
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        isIndeterminate = false
    }
    private val startStop = MainUiViews.action(context, "", theme, true) { primaryGesture() }
    private val cancel = MainUiViews.action(context, t("取消本次录音", "Cancel recording"), theme, false) {
        dispatchControl { port?.cancelFromUserGesture() }
    }
    private val rawTitle = MainUiViews.text(context, t("原文", "Original"), 14f, theme.secondaryText)
    private val raw = MainUiViews.text(context, "", 16f, theme.text)
    private val finalTitle = MainUiViews.text(context, t("结果", "Result"), 14f, theme.secondaryText)
    private val result = MainUiViews.text(context, "", 16f, theme.text)
    private val copyResult = MainUiViews.action(context, t("复制结果", "Copy result"), theme, false) {
        val text = state.finalText.ifBlank { state.rawText }
        if (!closed && text.isNotBlank()) {
            val notice = try {
                val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                    ?: error("Clipboard unavailable")
                clipboard.setPrimaryClip(ClipData.newPlainText("OpenLess", text))
                t("已复制到剪贴板，未写入外部输入框。", "Copied to clipboard; no external editor was modified.")
            } catch (_: RuntimeException) {
                t("复制未完成，请重试。", "Copy did not complete. Please retry.")
            }
            if (copyFeedback == null) permissionMessage = notice else copyFeedback = notice
            render()
        }
    }
    val hasLiveRecording: Boolean get() = state.phase in setOf(MainRecordingPhase.PREPARING,
        MainRecordingPhase.STARTING, MainRecordingPhase.RECORDING, MainRecordingPhase.PROCESSING)
    private fun t(zh: String, en: String) = copy.text(zh, en)

    init {
        orientation = VERTICAL
        setPadding(context.dp(16), context.dp(16), context.dp(16), context.dp(16))
        // Use the shared card surface without reaching into internal drawable helpers.
        background = MainUiViews.card(context, theme).background
        for (view in listOf(title, status, permission, level, startStop, cancel, rawTitle, raw, finalTitle, result, copyResult)) {
            addView(view, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT).apply { bottomMargin = context.dp(10) })
        }
        render()
        val token = generation
        observer = port?.observe { next ->
            val delivery = Runnable {
                if (!closed && generation == token) bind(next)
            }
            if (Looper.myLooper() == Looper.getMainLooper()) delivery.run() else main.post(delivery)
        }
    }

    fun bindAvailability(supported: Boolean) {
        this.supported = supported
        render()
    }
    fun bindPermission(granted: Boolean, requestPending: Boolean = false, message: String = "") {
        permissionGranted = granted
        permissionPending = requestPending
        permissionMessage = message
        render()
    }
    internal fun reservePermissionLabel() {
        if (copyFeedback == null) copyFeedback = ""
    }
    internal fun isPermissionFeedbackVisible(expected: String, unobscuredBottom: Int): Boolean {
        if (closed || !permission.isShown || !permission.isLaidOut || permission.isLayoutRequested ||
            permission.layout == null || !expected.contentEquals(permission.text)) return false
        var ancestor: View? = permission
        while (ancestor != null) {
            if (ancestor.alpha <= 0f) return false
            ancestor = ancestor.parent as? View
        }
        val bounds = Rect()
        return permission.getGlobalVisibleRect(bounds) && !bounds.isEmpty && bounds.bottom <= unobscuredBottom &&
            bounds.width() == permission.width && bounds.height() == permission.height
    }
    fun bind(next: MainRecordingState) {
        if (closed) return
        pendingFrom?.let { pending ->
            if (next.phase != pending.phase || next.sessionId != pending.sessionId || next.error != pending.error || !next.available)
                pendingFrom = null
        }
        if (copyFeedback != null && (next.sessionId != state.sessionId || next.phase != state.phase)) copyFeedback = ""
        state = next
        localError = ""
        render()
    }
    override fun close() {
        if (closed) return
        closed = true
        generation++
        observer?.close(); observer = null
        pendingFrom = null
        startStop.isEnabled = false; cancel.isEnabled = false; copyResult.isEnabled = false
        // Closing the View is intentionally not a cancellation of process-owned capture.
    }

    private fun primaryGesture() {
        if (closed || !startStop.isEnabled || pendingFrom != null) return
        if (state.phase == MainRecordingPhase.RECORDING) dispatchControl { port?.stopFromUserGesture() }
        else {
            copyFeedback = null
            if (permissionGranted) pendingFrom = state
            render()
            try { onStartGesture() }
            catch (_: RuntimeException) { pendingFrom = null; localError = t("无法开始，请检查权限和录音服务。", "Could not start. Check permission and recording service."); render() }
        }
    }
    private fun dispatchControl(action: () -> Unit) {
        if (closed || port == null || pendingFrom != null) return
        val allowed = state.available && supported && (state.phase == MainRecordingPhase.RECORDING ||
            state.phase == MainRecordingPhase.PROCESSING || state.phase == MainRecordingPhase.STARTING || state.phase == MainRecordingPhase.PREPARING)
        if (!allowed) return
        pendingFrom = state
        render()
        try { action() }
        catch (_: RuntimeException) { pendingFrom = null; localError = t("操作未完成，请检查录音状态。", "Action did not complete. Check recording state."); render() }
    }
    private fun render() {
        val ready = supported && port != null && state.available
        val busy = hasLiveRecording
        val idle = state.phase in setOf(MainRecordingPhase.IDLE, MainRecordingPhase.COMPLETED, MainRecordingPhase.ERROR)
        val message = when {
            !supported -> t("录音端口迁移中；不代表已准备好录音。", "Recording port migration is in progress; recording is not ready.")
            port == null -> t("录音控制器尚未接入。", "The recording controller is not connected.")
            !state.available -> state.error.ifBlank { t("录音服务尚未准备好。", "Recording service is not ready.") }
            localError.isNotBlank() -> localError
            state.error.isNotBlank() -> state.error
            else -> when (state.phase) {
                MainRecordingPhase.IDLE -> t("点按开始录音", "Tap to start recording")
                MainRecordingPhase.PREPARING -> t("正在准备录音…", "Preparing recording…")
                MainRecordingPhase.STARTING -> t("正在启动麦克风…", "Starting microphone…")
                MainRecordingPhase.RECORDING -> t("正在录音", "Recording")
                MainRecordingPhase.PROCESSING -> t("正在识别与处理…", "Recognizing and processing…")
                MainRecordingPhase.COMPLETED -> t("处理完成，结果未自动写入外部输入框。", "Completed. Results have not been inserted into an external editor.")
                MainRecordingPhase.ERROR -> t("本次录音未完成，可重新开始。", "Recording did not complete. You can start again.")
            }
        }
        val notice = copyFeedback
        status.text = if (notice.isNullOrEmpty()) message else "$message\n$notice"
        status.contentDescription = status.text
        permission.text = when {
            permissionMessage.isNotBlank() -> permissionMessage
            permissionPending -> t("正在等待麦克风授权；授权后请再次点按开始。", "Waiting for microphone permission. Tap Start again after allowing it.")
            !permissionGranted && ready -> t("首次点按仅请求麦克风权限，不会自动开始录音。", "The first tap only requests microphone permission; recording will not start automatically.")
            else -> ""
        }
        permission.visibility = if (permission.text.isBlank()) GONE else VISIBLE
        level.visibility = if (state.phase == MainRecordingPhase.RECORDING) VISIBLE else GONE
        val actual = if (state.level.isFinite() && state.phase == MainRecordingPhase.RECORDING) state.level.coerceIn(0f, 1f) else 0f
        level.progress = (actual * 100).toInt()
        startStop.text = when {
            state.phase == MainRecordingPhase.RECORDING -> t("停止录音", "Stop recording")
            busy -> t("正在处理…", "Working…")
            !permissionGranted -> t("启用麦克风", "Enable microphone")
            else -> t("开始录音", "Start recording")
        }
        startStop.isEnabled = !closed && ready && !permissionPending && pendingFrom == null && (idle || state.phase == MainRecordingPhase.RECORDING)
        cancel.visibility = if (busy) VISIBLE else GONE
        cancel.isEnabled = !closed && ready && pendingFrom == null && busy
        raw.text = state.rawText
        result.text = state.finalText
        raw.visibility = if (state.rawText.isBlank()) GONE else VISIBLE; rawTitle.visibility = raw.visibility
        result.visibility = if (state.finalText.isBlank()) GONE else VISIBLE; finalTitle.visibility = result.visibility
        copyResult.visibility = if (state.finalText.isBlank() && state.rawText.isBlank()) GONE else VISIBLE
        copyResult.isEnabled = !closed && !busy && copyResult.visibility == VISIBLE
    }
}
