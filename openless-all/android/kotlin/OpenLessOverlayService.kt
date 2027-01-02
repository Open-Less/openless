package com.openless.app

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.Toast
import kotlin.math.abs
import org.json.JSONObject
import java.util.LinkedHashSet
import java.util.concurrent.atomic.AtomicLong

internal fun shouldIgnoreOverlayRecordingFrame(processing: Boolean, message: String?): Boolean =
    processing && message.isNullOrBlank()

internal enum class OverlayRecordingFrameAction {
    /** 排队中的电平帧，忽略。 */
    IGNORE,

    /** 非本入口发起的录音：只镜像显示，绝不做麦克风 FGS 提升/失败自动取消/生命周期清理。 */
    MIRROR_ONLY,

    /** 本入口发起的录音：保留原有 FGS 提升与失败取消行为。 */
    PROMOTE_AND_SHOW,
}

internal fun overlayRecordingFrameAction(
    ownsSession: Boolean,
    processing: Boolean,
    message: String?,
): OverlayRecordingFrameAction = when {
    shouldIgnoreOverlayRecordingFrame(processing, message) -> OverlayRecordingFrameAction.IGNORE
    !ownsSession -> OverlayRecordingFrameAction.MIRROR_ONLY
    else -> OverlayRecordingFrameAction.PROMOTE_AND_SHOW
}

/**
 * 只有本入口发起的录音，自动失败清理才可以取消会话；外部（IME/热键）发起的会话
 * 必须交由对应入口处理，避免悬浮球自动清理误取消别人的听写。
 *
 * 该启动意图会在 native start 成功返回真实 sessionId 后绑定；带 sessionId 的帧在绑定
 * 前一律按外部镜像处理，避免异步 start 与其他入口重叠时误取得控制权。
 */
internal fun shouldAutoCancelOwnedSession(ownsSession: Boolean): Boolean = ownsSession

/** Mirrored external sessions are display-only and never accept overlay controls. */
internal fun canControlOverlayRecording(ownsSession: Boolean): Boolean = ownsSession

/** 悬浮球自身"已发起录音"的启动意图状态；终态/取消/失败/手动手势都释放。 */
internal class OverlaySessionOwnership {
    var owned: Boolean = false
        private set
    private var sessionId: String? = null

    fun markStarted() {
        owned = true
        sessionId = null
    }

    fun bindSession(sessionId: String?) {
        if (owned && this.sessionId == null && !sessionId.isNullOrBlank()) this.sessionId = sessionId
    }

    fun hasBoundSession(): Boolean = owned && sessionId != null

    fun boundSessionId(): String? = if (owned) sessionId else null

    fun matches(frameSessionId: String?): Boolean {
        if (!owned || sessionId == null || frameSessionId == null) return false
        return frameSessionId == sessionId
    }

    fun canControl(frameSessionId: String?): Boolean = matches(frameSessionId)

    fun release() {
        owned = false
        sessionId = null
    }
}

/** Thread-safe, read-only overlay geometry snapshot for diagnostics. */
data class OverlayDiagnostics(
    val visible: Boolean,
    val rootCount: Int,
    val x: Int,
    val y: Int,
    val widthPx: Int,
    val heightPx: Int,
    val widthDp: Float,
    val heightDp: Float,
)

internal enum class OverlayVisualState { Idle, Armed, Recording, Processing, Error }

/** The shared service is also staged into the legacy host, without Compose. Only
 * the standalone candidate supplies a renderer, never an Activity or a token. */
internal abstract class OverlayBallWindow(context: android.content.Context) : FrameLayout(context) {
    abstract val face: View
    // Native OnTouchListener arbitrates drag, recording and swipe ownership.
    var dispatchNativeTouch: ((MotionEvent) -> Boolean)? = null
    var cancelNativeRecording: (() -> Unit)? = null
    // Discarding a touch must not terminate its recording.
    var discardNativeGesture: (() -> Unit)? = null
    abstract fun configure(tapMode: Boolean)
    abstract fun render(state: OverlayVisualState, available: Boolean, activeRequestId: Long?)
    abstract fun approveTap()
    abstract fun disposeFace()

    companion object {
        var candidate: ((android.content.Context) -> OverlayBallWindow)? = null
    }
}

/** Foreground service + TYPE_APPLICATION_OVERLAY floating dictation control. */
class OpenLessOverlayService : Service(), OpenLessOverlayBridge.OverlayStateListener {

    private var windowManager: WindowManager? = null
    private var rootView: FrameLayout? = null
    private var layoutParams: WindowManager.LayoutParams? = null
    private var recording = false
        set(value) {
            val wasRecording = field
            field = value
            if (nativeCapture == null && wasRecording && !value) demoteFromRecordingForeground()
        }
    private var processing = false
    private var keyboardVisible = false
    private var armed = false
    private var dragStartX = 0
    private var dragStartY = 0
    private var paramStartX = 0
    private var paramStartY = 0
    private var dragging = false
    private var longPressRecording = false
    private var pendingSwipe: SwipeDirection? = null
    private var showingSwipePreview = false
    private var swipeConsumed = false
    private var nativeGestureInterrupted = false
    private val sessionOwnership = OverlaySessionOwnership()
    private var currentFrameSessionId: String? = null
    private val retiredMirrorSessionIds = LinkedHashSet<String>()
    private var pendingStartCancellationGeneration: Long? = null
    private var acceptLegacyOwnedFrames = false
    private var nextStartGeneration = android.os.SystemClock.elapsedRealtimeNanos()
    private var activeStartGeneration = 0L
    private val startTimeoutHandler = Handler(Looper.getMainLooper())
    private var startTimeoutRunnable: Runnable? = null

    private fun clearStartTimeout() {
        startTimeoutRunnable?.let(startTimeoutHandler::removeCallbacks)
        startTimeoutRunnable = null
    }

    private fun armStartTimeout(startGeneration: Long) {
        clearStartTimeout()
        val timeout = Runnable {
            if (!sessionOwnership.owned || activeStartGeneration != startGeneration || sessionOwnership.hasBoundSession()) return@Runnable
            pendingStartCancellationGeneration = startGeneration
            val cancelResult = runCatching { OpenLessNative.nativeCancelDictationStart(startGeneration) }
            if (cancelResult.isFailure) {
                recording = true
                processing = false
                applyVisualState(OverlayVisualState.Error)
                showToast("语音取消失败，可重试取消")
                return@Runnable
            }
            recording = false
            processing = true
            applyVisualState(OverlayVisualState.Processing)
            showToast("语音启动超时，正在取消")
        }
        startTimeoutRunnable = timeout
        startTimeoutHandler.postDelayed(timeout, 10_000L)
    }

    private var nativeCapture: OpenLessProducerCaptureBridge? = null
    private val nativeGeneration = nextNativeIdentity()
    private var nativeTargetEpoch = 0L
    private var nativeBinding: OverlayProducerBinding? = null
    private var nativeObserver: AutoCloseable? = null
    private var nativeRoot: View? = null
    private var nativeMirrorSession: String? = null
    private var nativeAlive = false

    /** Verifies [root] and [binding] are still the active overlay instance. */
    private fun nativeListenerLive(root: View, binding: OverlayProducerBinding): Boolean =
        nativeAlive && nativeCapture != null && nativeRoot === root && rootView === root &&
            nativeBinding === binding && binding.owner.generation == nativeGeneration &&
            binding.owner.targetEpoch == nativeTargetEpoch && root.isAttachedToWindow

    private fun currentOverlayVisual() = when {
        recording -> OverlayVisualState.Recording
        processing -> OverlayVisualState.Processing
        armed -> OverlayVisualState.Armed
        else -> OverlayVisualState.Idle
    }

    private fun renderNativeBall(ball: OverlayBallWindow, state: OverlayVisualState, swipePreview: Boolean = false) {
        val binding = nativeBinding
        val live = binding != null && nativeListenerLive(ball, binding)
        // A producer frame supersedes the preview even if both display Error.
        // The pending direction still belongs to the gesture, not the display.
        showingSwipePreview = swipePreview
        ball.render(state, available = live && nativeMirrorSession == null && binding?.ending == false,
            activeRequestId = binding?.takeIf { live && it.active }?.requestId)
    }

    private fun bindNativeRoot(root: View) {
        val bridge = nativeCapture ?: return
        if (nativeRoot === root && nativeBinding != null) return
        revokeNativeRoot()
        check(nativeTargetEpoch < Long.MAX_VALUE)
        val owner = CaptureProducerOwner(CaptureProducerSource.OVERLAY, nativeGeneration, ++nativeTargetEpoch)
        val binding = OverlayProducerBinding(owner, ::nextNativeIdentity)
        nativeRoot = root
        nativeBinding = binding
        root.isEnabled = true
        root.isClickable = true
        root.setOnClickListener { clicked ->
            if (nativeListenerLive(root, binding) && clicked === root) handleIconClick()
        }
        (root.layoutParams as? WindowManager.LayoutParams)?.let { attachDragHandler(root, it) }
        try {
            bridge.updateOwner(owner, active = true, attached = root.isAttachedToWindow, sensitive = false)
            nativeObserver = bridge.observe(owner) { json ->
                android.os.Handler(android.os.Looper.getMainLooper()).post {
                    if (nativeAlive && nativeRoot === root && nativeBinding === binding) nativeProducerEvent(binding, json)
                }
            }
            if (root is OverlayBallWindow) {
                root.discardNativeGesture = {
                    if (nativeListenerLive(root, binding)) {
                        val preview = pendingSwipe != null && showingSwipePreview
                        resetTouchState()
                        if (preview) renderNativeBall(root, currentOverlayVisual())
                    }
                }
            }
            fun publishIfAttached() {
                if (root is OverlayBallWindow && nativeListenerLive(root, binding)) {
                    renderNativeBall(root, currentOverlayVisual())
                }
            }
            root.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(view: View) {
                    if (nativeAlive && nativeRoot === view && nativeBinding === binding) {
                        runCatching { bridge.updateOwner(owner, active = true, attached = view.isAttachedToWindow, sensitive = false) }
                            .onSuccess { publishIfAttached() }
                            .onFailure { revokeNativeRoot() }
                    }
                }
                override fun onViewDetachedFromWindow(view: View) {
                    if (nativeRoot === view && nativeBinding === binding) revokeNativeRoot()
                    view.removeOnAttachStateChangeListener(this)
                }
            })
            // A retained window will not receive another attach or necessarily a producer frame.
            publishIfAttached()
        } catch (error: RuntimeException) {
            Log.e(TAG, "Native overlay owner binding failed: ${error.javaClass.simpleName}")
            revokeNativeRoot()
            showToast("语音控制未就绪，请返回 OpenLess 重试")
        }
    }

    private fun revokeNativeRoot() {
        if (nativeCapture == null) return
        val binding = nativeBinding
        val previousRoot = nativeRoot
        nativeBinding = null
        nativeRoot = null
        previousRoot?.let {
            it.setOnClickListener(null)
            it.setOnTouchListener(null)
            it.isClickable = false
            it.isEnabled = false
            // Do not dispose a still-attached Compose ball here. bindNativeRoot()
            // may be retrying the same WindowManager root after a bridge failure;
            // disposal is terminal and would leave that root blank/unresponsive.
            // removeOverlayRoot()/onDetachedFromWindow owns final face teardown.
            if (it is OverlayBallWindow) {
                it.discardNativeGesture = null
                it.render(OverlayVisualState.Idle, available = false, activeRequestId = null)
            }
        }
        nativeMirrorSession = null
        nativeObserver?.let { runCatching { it.close() } }
        nativeObserver = null
        if (binding != null) {
            binding.revoke()
            runCatching { nativeCapture?.revokeOwner(binding.owner) }
        }
        // Display state is not a microphone resource/foreground-service lease.
        if (nativeCapture != null) { recording = false; processing = false; armed = false }
        resetTouchState()
    }

    private fun resetTouchState() {
        dragging = false
        swipeConsumed = false
        pendingSwipe = null
        showingSwipePreview = false
        longPressRecording = false
    }

    private fun sendNative(command: OverlayProducerBinding.Command): Boolean {
        val binding = nativeBinding ?: return false
        val bridge = nativeCapture ?: return false
        if (binding.requestId != command.requestId) return false
        val request = JSONObject().put("action", command.action).put("requestId", command.requestId)
            .put("translation", command.translation).put("quickNote", command.quickNote)
        command.raw?.let { request.put("raw", it) }
        command.sessionId?.let { request.put("sessionId", it) }
        return try {
            val reply = JSONObject(bridge.command(binding.owner, request.toString()))
            check(reply.opt("ok") is Boolean)
            if (!reply.getBoolean("ok")) {
                Log.e(TAG, "Native overlay ${command.action} rejected")
                if (command.action == "start") binding.rejected(command.requestId)
                else if (command.action in setOf("stop", "cancel")) binding.endRejected(command.requestId)
                showToast("语音操作未被接受，请检查 OpenLess 中的配置")
                false
            } else true
        } catch (error: RuntimeException) {
            Log.e(TAG, "Native overlay ${command.action} transport failed: ${error.javaClass.simpleName}")
            if (command.action in setOf("stop", "cancel")) binding.endRejected(command.requestId)
            showToast("语音操作确认失败，可重试停止或取消；不会控制其他录音")
            false
        }
    }

    private fun nativeProducerEvent(binding: OverlayProducerBinding, text: String) {
        if (text.length > 131_072) return
        val event = runCatching { JSONObject(text) }.getOrNull() ?: return
        val id = event.opt("requestId") as? Number ?: return
        if (id !is Long && id !is Int) return
        val request = id.toLong()
        if (request <= 0 || request != binding.requestId) return
        val session = event.optString("sessionId").takeUnless { it.isBlank() || it == "null" }
        when (event.optString("kind")) {
            "notice" -> {
                if (session == null || !binding.owns(request, session) || event.opt("terminal") != false) return
                if (event.optString("error") == "StyleChangeFailed") {
                    showToast("风格切换失败；当前录音仍可继续或取消")
                }
            }
            "started" -> {
                if (session == null) return
                val alreadyBound = binding.owns(request, session)
                val pending = binding.started(request, session)
                if (!binding.owns(request, session) || alreadyBound) return
                nativeMirrorSession = null
                recording = false
                processing = binding.ending
                setArmed(!binding.ending)
                applyVisualState(if (binding.ending) OverlayVisualState.Processing else OverlayVisualState.Armed)
                pending?.let { if (!sendNative(it)) restoreNativeStopControl() }
            }
            "completed", "cancelled", "error" -> {
                if (event.opt("terminal") == false) {
                    showToast("此手势尚不可用；仍可取消当前录音")
                    return
                }
                if (!binding.terminal(request, session)) return
                recording = false; processing = false
                setArmed(false)
                if (event.optString("kind") == "error") {
                    applyVisualState(OverlayVisualState.Error)
                    showToast(CaptureFailureNotice.message(event.optString("error")))
                } else if (event.optString("kind") == "completed" && event.optString("inserted") == "copiedFallback") {
                    showToast("识别结果已复制，可粘贴到输入框")
                }
            }
        }
    }

    private fun beginNative(translation: Boolean = false) {
        if (nativeMirrorSession != null) return
        val binding = nativeBinding ?: return
        val command = binding.start(translation) ?: return
        processing = false
        setArmed(true)
        if (!sendNative(command) && !binding.active) {
            recording = false
            setArmed(false)
            applyVisualState(OverlayVisualState.Error)
        }
    }

    private fun endNative(cancel: Boolean = false, translation: Boolean = false, quickNote: Boolean = false) {
        val binding = nativeBinding ?: return
        if (!binding.active) return
        val command = binding.end(cancel = cancel, translation = translation, quickNote = quickNote)
        recording = false
        processing = true
        applyVisualState(OverlayVisualState.Processing)
        command?.let { if (!sendNative(it)) restoreNativeStopControl() }
    }

    private fun restoreNativeStopControl() {
        recording = nativeBinding?.active == true
        processing = false
        setArmed(false)
        applyVisualState(if(recording) OverlayVisualState.Recording else OverlayVisualState.Idle)
    }

    override fun onCapsuleStateChangedWithSession(state: String, message: String?, level: Float, sessionId: String?) {
        if (nativeCapture == null) {
            handleCapsuleStateChanged(state, message, level, sessionId)
            return
        }
        val binding = nativeBinding ?: return
        when (binding.classify(sessionId)) {
            OverlayProducerBinding.Frame.IGNORE -> return
            OverlayProducerBinding.Frame.OWN -> {
                when (state) {
                    "starting" -> if (!binding.ending) {
                        recording = false; processing = false; setArmed(true)
                        applyVisualState(OverlayVisualState.Armed)
                    }
                    "recording" -> if (!binding.ending) { recording = true; processing = false; applyVisualState(OverlayVisualState.Recording) }
                    "transcribing", "polishing" -> { recording = false; processing = true; applyVisualState(OverlayVisualState.Processing) }
                    "done", "idle", "cancelled", "error" -> {
                        recording = false
                        processing = true
                        applyVisualState(OverlayVisualState.Processing)
                    }
                }
            }
            OverlayProducerBinding.Frame.MIRROR -> {
                if (state == "recording") {
                    if (nativeMirrorSession == sessionId && shouldIgnoreOverlayRecordingFrame(processing, message)) return
                    nativeMirrorSession = sessionId
                    // The IME owns this capture. Never present an unresponsive red stop control
                    // or steal its audio/focus lease; restore this root after that session ends.
                    rootView?.visibility = View.GONE
                    recording = false; processing = false
                    applyVisualState(OverlayVisualState.Idle)
                } else if (nativeMirrorSession == sessionId) {
                    recording = false
                    processing = state == "transcribing" || state == "polishing"
                    if (!processing) { nativeMirrorSession = null; rootView?.visibility = View.VISIBLE }
                    applyVisualState(if (processing) OverlayVisualState.Processing else OverlayVisualState.Idle)
                }
            }
        }
    }

    private lateinit var iconContainer: FrameLayout
    private lateinit var iconButton: View

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        nativeAlive = true
        nativeCapture = (application as? OpenLessProducerCaptureOwner)?.producerCaptureBridge
        if (nativeCapture != null) {
            instance = this
            OpenLessOverlayBridge.listener = this
            return
        }
        runCatching {
            OpenLessNative.nativeRegisterActivityContext(this)
            android.util.Log.i(
                "OpenLessDbg58c22b",
                """{"sessionId":"58c22b","hypothesisId":"A","location":"OpenLessOverlayService.onCreate","message":"registered overlay service context","data":{"hasCtx":${OpenLessNative.nativeHasRegisteredActivityContext()}},"timestamp":${System.currentTimeMillis()}}""",
            )
        }.onFailure { error ->
            android.util.Log.w(
                "OpenLessDbg58c22b",
                """{"sessionId":"58c22b","hypothesisId":"A","location":"OpenLessOverlayService.onCreate","message":"overlay register failed","data":{"error":"${error.message}"},"timestamp":${System.currentTimeMillis()}}""",
            )
        }
        try {
            OpenLessNative.requireBackendContract()
        } catch (error: Throwable) {
            Log.e(TAG, "backend contract handshake failed", error)
            stopSelf()
            return
        }
        instance = this
        OpenLessOverlayBridge.listener = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Log.i(
            TAG,
            "onStartCommand action=${intent?.action} startId=$startId rootAttached=${rootView?.isAttachedToWindow}",
        )
        val authority = application as? OpenLessOverlayAuthority
        if (intent?.action != ACTION_HIDE && authority != null && !authority.allowsNativeOverlay()) {
            hideOverlay()
            stopSelf(startId)
            return START_NOT_STICKY
        }
        when (intent?.action) {
            null, ACTION_SHOW -> showOverlay()
            ACTION_START_RECORDING -> {
                if (nativeCapture != null) {
                    showOverlay()
                    showToast("请点悬浮球开始语音输入")
                    return START_NOT_STICKY
                }
                if (!showOverlay()) {
                    stopSelf(startId)
                    return START_NOT_STICKY
                }
                if (!tryPromoteRecordingForeground()) {
                    abortRecordingStart(startId)
                    return START_NOT_STICKY
                }
                beginDictationFromOverlay()
            }
            ACTION_HIDE -> {
                releaseOverlayOwnership()
                hideOverlay()
                demoteFromRecordingForeground()
                stopSelf(startId)
            }
            ACTION_REPLACE_OVERLAY -> replaceOverlay()
            ACTION_TOGGLE_EXPAND -> {
                if (overlayDisplayAllowed()) {
                    handleIconClick()
                } else {
                    hideOverlay()
                }
            }
            ACTION_KEYBOARD_CHANGED -> handleKeyboardChanged(intent)
            ACTION_REFRESH_LAYOUT -> refreshOverlayLayout()
        }
        authority?.nativeOverlayStateChanged()
        return START_STICKY
    }

    override fun onDestroy() {
        nativeAlive = false
        revokeNativeRoot()
        releaseOverlayOwnership()
        if (OpenLessOverlayBridge.listener === this) {
            OpenLessOverlayBridge.listener = null
        }
        hideOverlay()
        if (instance === this) {
            instance = null
        }
        (application as? OpenLessOverlayAuthority)?.nativeOverlayStateChanged()
        // Also reached when the system kills the foreground service: sync native OVERLAY_VISIBLE=false so the state never sticks at true.
        if (nativeCapture == null) runCatching { OpenLessNative.nativeNotifyOverlayDestroyed() }
        android.util.Log.i(
            "OpenLessDbg58c22b",
            """{"sessionId":"58c22b","hypothesisId":"A","location":"OpenLessOverlayService.onDestroy","message":"unregistering overlay service context","timestamp":${System.currentTimeMillis()}}""",
        )
        if (nativeCapture == null) {
            runCatching { OpenLessNative.nativeUnregisterActivityContext(this) }
            runCatching { OpenLessNative.nativeRegisterActivityContext(applicationContext) }
        }
        super.onDestroy()
    }

    override fun onCapsuleStateChanged(state: String, message: String?, level: Float) {
        if (nativeCapture != null) return // Unscoped legacy frames never grant native control.
        handleCapsuleStateChanged(state, message, level, null)
    }

    override fun onOverlaySessionStarted(startGeneration: Long, sessionId: String) {
        if (!sessionOwnership.owned || startGeneration != activeStartGeneration) {
            runCatching { OpenLessNative.nativeCancelDictationSession(sessionId) }
            return
        }
        sessionOwnership.bindSession(sessionId)
        if (pendingStartCancellationGeneration == startGeneration) {
            pendingStartCancellationGeneration = null
            clearStartTimeout()
            recording = false
            processing = true
            applyVisualState(OverlayVisualState.Processing)
            runCatching { OpenLessNative.nativeCancelDictationSession(sessionId) }
                .onFailure {
                    recording = true
                    processing = false
                    applyVisualState(OverlayVisualState.Error)
                    showToast("语音取消失败，可重试取消")
                }
            currentFrameSessionId = sessionId
            return
        }
        clearStartTimeout()
        currentFrameSessionId = sessionId
    }

    override fun onOverlaySessionStartFailed(startGeneration: Long, message: String?) {
        if (!sessionOwnership.owned || startGeneration != activeStartGeneration) return
        if (message == "语音取消失败") {
            pendingStartCancellationGeneration = null
            clearStartTimeout()
            recording = true
            processing = false
            applyVisualState(OverlayVisualState.Error)
            if (message != null && message.isNotBlank()) showToast(message)
            return
        }
        releaseOverlayOwnership()
        recording = false
        processing = false
        applyVisualState(OverlayVisualState.Error)
        message?.takeIf { it.isNotBlank() }?.let { showToast(it) }
    }

    private fun isRetryableSessionCommandFailure(message: String?): Boolean =
        message == "语音停止失败" || message == "语音取消失败" || message == "语音服务不可用"

    private fun handleCapsuleStateChanged(
        state: String,
        message: String?,
        level: Float,
        sessionId: String?,
    ) {
        val legacyOwned = sessionId == null && sessionOwnership.owned && acceptLegacyOwnedFrames
        val frameOwned = sessionOwnership.matches(sessionId) || legacyOwned
        if (!sessionOwnership.owned && state == "recording" && sessionId != null && retiredMirrorSessionIds.contains(sessionId)) return
        if (sessionId == null && !legacyOwned) return
        if (!sessionOwnership.owned && currentFrameSessionId == null && state != "recording") return
        if (!sessionOwnership.owned && currentFrameSessionId != null && sessionId != currentFrameSessionId && state != "recording") return
        if (!sessionOwnership.owned) {
            if (currentFrameSessionId != null && currentFrameSessionId != sessionId && state != "recording") return
            currentFrameSessionId = sessionId
        } else if (frameOwned && sessionId != null) {
            currentFrameSessionId = sessionId
        }
        if (sessionOwnership.owned && !frameOwned) return
        when (state) {
            "recording" -> {
                when (overlayRecordingFrameAction(frameOwned, processing, message)) {
                    OverlayRecordingFrameAction.IGNORE -> return
                    OverlayRecordingFrameAction.MIRROR_ONLY -> {
                        recording = true
                        processing = false
                        applyVisualState(OverlayVisualState.Recording)
                        return
                    }
                    OverlayRecordingFrameAction.PROMOTE_AND_SHOW -> {
                        recording = true
                        processing = false
                        if (!tryPromoteRecordingForeground()) {
                            if (shouldAutoCancelOwnedSession(sessionOwnership.owned)) {
                                try {
                                    val ownedSessionId = sessionOwnership.boundSessionId() ?: sessionId
                                    if (ownedSessionId != null) {
                                        OpenLessNative.nativeCancelDictationSession(ownedSessionId)
                                    } else {
                                        OpenLessNative.nativeCancelDictation()
                                    }
                                } catch (error: Throwable) {
                                    Log.w(TAG, "cancel dictation bridge unavailable", error)
                                }
                            }
                            releaseOverlayOwnership()
                            return
                        }
                        applyVisualState(OverlayVisualState.Recording)
                    }
                }
            }
            "transcribing",
            "polishing" -> {
                if (sessionId != null && !frameOwned) {
                    recording = false
                    processing = true
                    applyVisualState(OverlayVisualState.Processing)
                    return
                }
                recording = false
                processing = true
                applyVisualState(OverlayVisualState.Processing)
            }
            "done" -> {
                if (sessionId != null && !frameOwned) {
                    if (!sessionOwnership.owned && sessionId == currentFrameSessionId) {
                        rememberRetiredMirrorSession(sessionId)
                        currentFrameSessionId = null
                    }
                    recording = false
                    processing = false
                    setArmed(false)
                    return
                }
                releaseOverlayOwnership()
                recording = false
                processing = false
                setArmed(false)
            }
            "error" -> {
                if (sessionId != null && !frameOwned) {
                    if (!sessionOwnership.owned && sessionId == currentFrameSessionId) {
                        rememberRetiredMirrorSession(sessionId)
                        currentFrameSessionId = null
                    }
                    recording = false
                    processing = false
                    setArmed(false)
                    applyVisualState(OverlayVisualState.Error)
                    message?.takeIf { it.isNotBlank() }?.let { showToast(it) }
                    return
                }
                val retryableCommandFailure =
                    frameOwned && sessionOwnership.hasBoundSession() && isRetryableSessionCommandFailure(message)
                if (!retryableCommandFailure) releaseOverlayOwnership()
                recording = retryableCommandFailure
                processing = false
                setArmed(false)
                applyVisualState(OverlayVisualState.Error)
                message?.takeIf { it.isNotBlank() }?.let { showToast(it) }
            }
            "cancelled",
            "idle" -> {
                if (sessionId != null && !frameOwned) {
                    if (!sessionOwnership.owned && sessionId == currentFrameSessionId) {
                        rememberRetiredMirrorSession(sessionId)
                        currentFrameSessionId = null
                    }
                    recording = false
                    processing = false
                    setArmed(false)
                    return
                }
                releaseOverlayOwnership()
                recording = false
                processing = false
                setArmed(false)
            }
        }
    }

    private fun showOverlay(): Boolean = withOverlayLock {
        if (!overlayDisplayAllowed()) {
            clearAllOverlayRoots()
            Log.i(TAG, "overlay show skipped by preference")
            return@withOverlayLock false
        }
        windowManager = getSystemService(WINDOW_SERVICE) as WindowManager
        reconcileOverlayRoots()
        overlayRoots.lastOrNull()?.let { existing ->
            val params = existing.layoutParams as? WindowManager.LayoutParams
            if (params != null) {
                refreshExistingOverlayLayout(existing, params)
                Log.i(TAG, "overlay already shown roots=${overlayRoots.size}")
                return@withOverlayLock true
            }
            removeOverlayRoot(existing)
            synchronized(overlayRoots) {
                overlayRoots.remove(existing)
            }
            if (rootView === existing) {
                rootView = null
                layoutParams = null
            }
        }
        attachNewOverlayRoot()
    }

    private fun replaceOverlay() = withOverlayLock {
        windowManager = windowManager ?: getSystemService(WINDOW_SERVICE) as WindowManager
        reconcileOverlayRoots()
        val removed = clearAllOverlayRoots()
        if (removed > 0) {
            Log.i(TAG, "overlay replace cleared removed=$removed")
        }
        if (!overlayDisplayAllowed()) {
            Log.i(TAG, "overlay replace skipped by preference")
            return@withOverlayLock
        }
        if (!canDrawOverlays()) {
            Log.i(TAG, "overlay replace skipped no overlay permission")
            return@withOverlayLock
        }
        if (!attachNewOverlayRoot()) {
            return@withOverlayLock
        }
        if (recording) {
            tryPromoteRecordingForeground()
        }
        Log.i(TAG, "overlay replaced roots=1")
    }

    private fun hideOverlay() = withOverlayLock {
        val removed = clearAllOverlayRoots()
        if (!overlayDisplayAllowed()) {
            OpenLessAccessibilityService.sendVocabularyCommand("refresh")
        }
        if (removed > 0) {
            Log.i(TAG, "overlay hidden removed=$removed")
        }
    }

    private fun clearAllOverlayRoots(): Int {
        revokeNativeRoot()
        windowManager = windowManager ?: getSystemService(WINDOW_SERVICE) as WindowManager
        val views =
            synchronized(overlayRoots) {
                (overlayRoots + listOfNotNull(rootView)).distinct().also {
                    overlayRoots.clear()
                }
            }
        views.forEach { view ->
            removeOverlayRoot(view)
        }
        rootView = null
        layoutParams = null
        return views.size
    }

    private fun attachNewOverlayRoot(): Boolean {
        val savedPosition = loadSavedPosition()
        val params =
            WindowManager.LayoutParams(
                    WindowManager.LayoutParams.WRAP_CONTENT,
                    WindowManager.LayoutParams.WRAP_CONTENT,
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
                    } else {
                        @Suppress("DEPRECATION") WindowManager.LayoutParams.TYPE_PHONE
                    },
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                        WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                        WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                    PixelFormat.TRANSLUCENT,
                )
                .apply {
                    gravity = Gravity.TOP or Gravity.START
                    x = savedPosition.first
                    y = savedPosition.second
                }
        layoutParams = params

        val candidate = if (nativeCapture != null) OverlayBallWindow.candidate?.invoke(this) else null
        val root = candidate ?: FrameLayout(this).apply {
            contentDescription = "OpenLess"
            isClickable = true
            isFocusable = false
            if (nativeCapture == null) setOnClickListener { handleIconClick() }
        }
        iconContainer = root
        iconButton = candidate?.face ?: buildIconButton()
        root.addView(
            iconButton,
            FrameLayout.LayoutParams(1, 1, Gravity.CENTER),
        )
        applyOverlaySize(root)
        attachDragHandler(root, params)
        return try {
            windowManager?.addView(root, params)
            rootView = root
            bindNativeRoot(root)
            synchronized(overlayRoots) {
                overlayRoots.add(root)
            }
            Log.i(TAG, "overlay shown x=${params.x} y=${params.y} roots=${overlayRoots.size}")
            applyVisualState(currentOverlayVisual())
            true
        } catch (error: Throwable) {
            Log.w(TAG, "show overlay failed", error)
            candidate?.disposeFace()
            layoutParams = null
            false
        }
    }

    private fun canDrawOverlays(): Boolean {
        return OpenLessPermissionBridge.canDrawOverlaysSafely(this)
    }

    private fun overlayDisplayAllowed(): Boolean {
        val authority = application as? OpenLessOverlayAuthority
        return (authority == null || authority.allowsNativeOverlay()) &&
            OpenLessAndroidPreferences.overlayDisplayAllowed(this)
    }

    private fun refreshExistingOverlayLayout(
        root: FrameLayout,
        params: WindowManager.LayoutParams,
    ) {
        rootView = root
        bindNativeRoot(root)
        layoutParams = params
        iconContainer = root
        root.getChildAt(0)?.let { iconButton = it }
        applyOverlaySize(root)
        attachDragHandler(root, params)
        clampToScreen(params)
        windowManager?.updateViewLayout(root, params)
    }

    private fun refreshOverlayLayout() = withOverlayLock {
        windowManager = windowManager ?: getSystemService(WINDOW_SERVICE) as WindowManager
        reconcileOverlayRoots()
        if (!overlayDisplayAllowed()) {
            clearAllOverlayRoots()
            Log.i(TAG, "overlay refresh skipped by preference")
            return@withOverlayLock
        }
        val root = overlayRoots.lastOrNull() ?: rootView
        if (root == null || !root.isAttachedToWindow) {
            Log.i(TAG, "overlay refresh skipped roots=0")
            return@withOverlayLock
        }
        val params = root.layoutParams as? WindowManager.LayoutParams
        if (params == null) {
            Log.i(TAG, "overlay refresh skipped roots=0")
            return@withOverlayLock
        }
        refreshExistingOverlayLayout(root, params)
        val sizeDp = OpenLessAndroidPreferences.overlaySizeDp(this)
        Log.i(TAG, "overlay layout refreshed sizeDp=$sizeDp roots=1")
    }

    private fun reconcileOverlayRoots() {
        val roots =
            synchronized(overlayRoots) {
                (overlayRoots + listOfNotNull(rootView))
                    .distinct()
                    // addView() registers a ViewRoot before the first traversal
                    // attaches the View. A second SHOW in that interval must reuse
                    // it, not revoke its handlers and leave an orphan overlay.
                    .filter { it.isAttachedToWindow || it.parent != null }
                    .also {
                        overlayRoots.clear()
                        overlayRoots.addAll(it)
                    }
            }
        if (roots.isEmpty()) {
            revokeNativeRoot()
            rootView = null
            layoutParams = null
            return
        }
        roots.dropLast(1).forEach { staleRoot ->
            removeOverlayRoot(staleRoot)
            synchronized(overlayRoots) {
                overlayRoots.remove(staleRoot)
            }
        }
        val activeRoot = roots.last()
        synchronized(overlayRoots) {
            overlayRoots.clear()
            overlayRoots.add(activeRoot)
        }
        rootView = activeRoot
        layoutParams = activeRoot.layoutParams as? WindowManager.LayoutParams
        Log.i(TAG, "reconciled overlay roots kept=1 removed=${roots.size - 1}")
    }

    private fun removeOverlayRoot(view: FrameLayout) {
        (view as? OverlayBallWindow)?.disposeFace()
        try {
            // WindowManager owns pending roots too. Waiting for isAttached
            // leaks windows when HIDE/replacement races the first traversal.
            windowManager?.removeViewImmediate(view)
        } catch (error: Throwable) {
            Log.w(TAG, "remove overlay root failed", error)
        }
    }

    private fun buildIconButton(): ImageView {
        return ImageView(this).apply {
            setImageResource(R.drawable.ic_overlay_logo)
            scaleType = ImageView.ScaleType.CENTER_INSIDE
            setPadding(0, 0, 0, 0)
            contentDescription = "OpenLess"
            isClickable = false
            isFocusable = false
        }
    }

    private fun applyOverlaySize(container: FrameLayout) {
        if (!::iconButton.isInitialized) return
        val sizeDp = OpenLessAndroidPreferences.overlaySizeDp(this)
        val paddingDp = overlayPaddingDp(sizeDp)
        val imageSizePx = dp((sizeDp - paddingDp * 2).coerceAtLeast(MIN_ICON_IMAGE_SIZE_DP))
        val paddingPx = dp(paddingDp)
        // Keep the exact rounded pixel footprint, including the legacy padding.
        val ball = container as? OverlayBallWindow
        val inset = if (ball == null) paddingPx else 0
        val childSize = imageSizePx + 2 * (paddingPx - inset)
        ball?.configure(isTapActivationMode())
        container.setPadding(inset, inset, inset, inset)
        (iconButton.layoutParams as? FrameLayout.LayoutParams)?.let { childParams ->
            childParams.width = childSize
            childParams.height = childSize
            childParams.gravity = Gravity.CENTER
            iconButton.layoutParams = childParams
        }
        container.requestLayout()
        Log.i(TAG, "overlay size applied sizeDp=$sizeDp imagePx=$imageSizePx")
    }

    private fun overlayPaddingDp(sizeDp: Int): Int {
        return (sizeDp * ICON_PADDING_DP / DEFAULT_ICON_SIZE_DP).coerceIn(8, 20)
    }

    private fun rememberRetiredMirrorSession(sessionId: String) {
        retiredMirrorSessionIds.add(sessionId)
        while (retiredMirrorSessionIds.size > 32) {
            retiredMirrorSessionIds.iterator().next().let(retiredMirrorSessionIds::remove)
        }
    }

    private fun releaseOverlayOwnership() {
        clearStartTimeout()
        pendingStartCancellationGeneration = null
        sessionOwnership.release()
        currentFrameSessionId = null
        acceptLegacyOwnedFrames = false
    }

    private fun overlayControlsOwned(): Boolean =
        canControlOverlayRecording(sessionOwnership.canControl(currentFrameSessionId))

    private fun handleIconClick() {
        if (nativeCapture != null) {
            val binding = nativeBinding ?: return
            if (nativeMirrorSession != null) { showToast("当前录音由输入法控制，请在键盘中停止"); return }
            // Match the legacy tap contract: stopping/recognising is not a cancel
            // button. A double tap or an impatient retry must not discard output.
            if (binding.ending) return
            if (binding.active) endNative() else if (isTapActivationMode()) beginNative()
            return
        }
        if (processing) return
        if (recording) {
            if (!overlayControlsOwned()) {
                if (sessionOwnership.owned && !sessionOwnership.hasBoundSession()) {
                    runCatching { OpenLessNative.nativeCancelDictationStart(activeStartGeneration) }
                    releaseOverlayOwnership()
                    recording = false
                    processing = false
                    applyVisualState(OverlayVisualState.Idle)
                }
                return
            }
            stopRecordingFromOverlay()
            return
        }
        if (!isTapActivationMode()) {
            return
        }
        startRecordingFromOverlay()
    }

    private fun handleKeyboardChanged(intent: Intent) {
        val visible = intent.getBooleanExtra(EXTRA_KEYBOARD_VISIBLE, false)
        keyboardVisible = visible
        Log.i(TAG, "keyboard changed visible=$visible")
        if (visible) {
            showOverlay()
            return
        }
        if (!recording && !processing) {
            hideOverlay()
        }
    }

    private fun attachDragHandler(view: View, params: WindowManager.LayoutParams) {
        val native = nativeCapture != null
        val capturedBinding = if (native) nativeBinding else null
        if (native && (capturedBinding == null || nativeRoot !== view)) return
        val listener = View.OnTouchListener { touchedView, event ->
            if (native && (capturedBinding == null || touchedView !== view || !nativeListenerLive(view, capturedBinding))) {
                return@OnTouchListener true
            }
            if (event.actionMasked == MotionEvent.ACTION_DOWN) nativeGestureInterrupted = false
            if (event.actionMasked == MotionEvent.ACTION_POINTER_DOWN || event.actionMasked == MotionEvent.ACTION_POINTER_UP) {
                nativeGestureInterrupted = true
                return@OnTouchListener true
            }
            if (nativeGestureInterrupted) {
                if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
                    nativeGestureInterrupted = false
                    resetTouchState()
                }
                return@OnTouchListener true
            }
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    resetTouchState()
                    if (processing && !(nativeCapture != null && nativeBinding?.active == true)) {
                        return@OnTouchListener true
                    }
                    dragStartX = event.rawX.toInt()
                    dragStartY = event.rawY.toInt()
                    paramStartX = params.x
                    paramStartY = params.y
                    val tapMode = isTapActivationMode()
                    (touchedView as? OverlayBallWindow)?.configure(tapMode)
                    if (!tapMode && touchedView is OverlayBallWindow && capturedBinding?.active == true) {
                        // A discarded hold leaves capture running. Reacquire release on a fresh
                        // DOWN, not the old tail. The ball fences UP by binding and request.
                        longPressRecording = !capturedBinding.ending && nativeMirrorSession == null && !processing
                    } else if (!tapMode && !recording && !processing) {
                        longPressRecording = true
                        startRecordingFromOverlay()
                    }
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.rawX.toInt() - dragStartX
                    val dy = event.rawY.toInt() - dragStartY
                    val verticalSwipe = detectVerticalSwipe(dx, dy)
                    if (
                        ((recording && overlayControlsOwned()) || (nativeCapture != null && nativeBinding?.active == true)) &&
                            verticalSwipe != null &&
                            gestureAction(verticalSwipe) != "none" &&
                            !swipeConsumed
                    ) {
                        pendingSwipe = verticalSwipe
                        swipeConsumed = true
                        applySwipePreview(verticalSwipe)
                        return@OnTouchListener true
                    }
                    val swipe = detectHorizontalSwipe(dx, dy)
                    if (
                        ((recording && overlayControlsOwned()) || armed || longPressRecording || (nativeCapture != null && nativeBinding?.active == true)) &&
                            swipe != null &&
                            gestureAction(swipe) != "none" &&
                            !swipeConsumed
                    ) {
                        pendingSwipe = swipe
                        swipeConsumed = true
                        applySwipePreview(swipe)
                        return@OnTouchListener true
                    }
                    if (
                        !processing &&
                            !armed &&
                            !recording &&
                            !longPressRecording &&
                            (abs(dx) > DRAG_SLOP_PX || abs(dy) > DRAG_SLOP_PX)
                    ) {
                        dragging = true
                        params.x = paramStartX + dx
                        params.y = paramStartY + dy
                        clampToScreen(params)
                        rootView?.let { windowManager?.updateViewLayout(it, params) }
                    }
                    true
                }
                MotionEvent.ACTION_UP -> {
                    if (!dragging) {
                        val swipe = pendingSwipe
                        if (swipe != null) {
                            commitSwipe(swipe)
                            // Auxiliary actions need not publish a frame (notably before started).
                            // Retire only the preview: any producer render, even an equal
                            // Processing projection, has already taken display ownership.
                            if (touchedView is OverlayBallWindow && showingSwipePreview &&
                                capturedBinding != null && nativeListenerLive(touchedView, capturedBinding)) {
                                renderNativeBall(touchedView, currentOverlayVisual())
                            }
                        } else if (longPressRecording || (!isTapActivationMode() && recording && overlayControlsOwned())) {
                            stopRecordingFromOverlay()
                        } else if (!isTapActivationMode()) {
                            setArmed(false)
                        } else if (!swipeConsumed) {
                            // Only this branch can admit a release to the candidate button.
                            if (touchedView is OverlayBallWindow) touchedView.approveTap()
                            else touchedView.performClick()
                        }
                    } else {
                        savePosition(params.x, params.y)
                    }
                    longPressRecording = false
                    pendingSwipe = null
                    swipeConsumed = false
                    true
                }
                MotionEvent.ACTION_CANCEL -> {
                    if (nativeCapture != null) {
                        if (longPressRecording && nativeBinding?.active == true && nativeBinding?.ending == false) {
                            endNative(cancel = true)
                        }
                        longPressRecording = false
                        pendingSwipe = null
                        swipeConsumed = false
                        return@OnTouchListener true
                    }
                    if (longPressRecording || (!isTapActivationMode() && recording && overlayControlsOwned())) {
                        stopRecordingFromOverlay()
                    }
                    longPressRecording = false
                    pendingSwipe = null
                    swipeConsumed = false
                    true
                }
                else -> false
            }
        }
        view.setOnTouchListener(listener)
        if (view is OverlayBallWindow) {
            view.dispatchNativeTouch = { event -> listener.onTouch(view, event) }
            view.cancelNativeRecording = {
                if (native && capturedBinding != null && nativeListenerLive(view, capturedBinding) &&
                    capturedBinding.active && !capturedBinding.ending) endNative(cancel = true)
            }
        }
    }

    private fun applyVisualState(state: OverlayVisualState, swipePreview: Boolean = false) {
        if (!::iconContainer.isInitialized || !::iconButton.isInitialized) return
        (iconContainer as? OverlayBallWindow)?.let { ball ->
            renderNativeBall(ball, state, swipePreview)
            return
        }
        val (alpha, fill, stroke, strokeWidth, enabled) =
            when (state) {
                OverlayVisualState.Idle ->
                    VisualStyle(
                        alpha = 0.58f,
                        fill = Color.parseColor("#66202A36"),
                        stroke = Color.parseColor("#66FFFFFF"),
                        strokeWidth = 1,
                        enabled = true,
                    )
                OverlayVisualState.Armed ->
                    VisualStyle(
                        alpha = 1f,
                        fill = Color.parseColor("#E6111827"),
                        stroke = Color.parseColor("#38BDF8"),
                        strokeWidth = 3,
                        enabled = true,
                    )
                OverlayVisualState.Recording ->
                    VisualStyle(
                        alpha = 1f,
                        fill = Color.parseColor("#E6111827"),
                        stroke = Color.parseColor("#F43F5E"),
                        strokeWidth = 3,
                        enabled = true,
                    )
                OverlayVisualState.Processing ->
                    VisualStyle(
                        alpha = 0.86f,
                        fill = Color.parseColor("#D1111827"),
                        stroke = Color.parseColor("#38BDF8"),
                        strokeWidth = 2,
                        enabled = true,
                    )
                OverlayVisualState.Error ->
                    VisualStyle(
                        alpha = 0.95f,
                        fill = Color.parseColor("#E67F1D1D"),
                        stroke = Color.parseColor("#EF4444"),
                        strokeWidth = 2,
                        enabled = true,
                    )
            }
        iconContainer.alpha = alpha
        iconContainer.isEnabled = enabled
        iconContainer.background = circleDrawable(fill, stroke, dp(strokeWidth))
        iconButton.isEnabled = enabled
    }

    private fun setArmed(value: Boolean) {
        armed = value
        if (!recording && !processing) {
            applyVisualState(if (value) OverlayVisualState.Armed else OverlayVisualState.Idle)
        }
    }

    private fun detectHorizontalSwipe(dx: Int, dy: Int): SwipeDirection? {
        if (abs(dx) < dp(SWIPE_THRESHOLD_DP)) return null
        if (abs(dy) > abs(dx) * SWIPE_VERTICAL_RATIO) return null
        return if (dx < 0) SwipeDirection.Left else SwipeDirection.Right
    }

    private fun detectVerticalSwipe(dx: Int, dy: Int): SwipeDirection? {
        if (abs(dy) < dp(SWIPE_THRESHOLD_DP)) return null
        if (abs(dx) > abs(dy) * SWIPE_VERTICAL_RATIO) return null
        return if (dy < 0) SwipeDirection.Up else SwipeDirection.Down
    }

    private fun gestureAction(direction: SwipeDirection): String {
        return OpenLessAndroidPreferences.overlayGestureAction(this, direction.name.lowercase())
    }

    private fun applySwipePreview(direction: SwipeDirection) {
        when (gestureAction(direction)) {
            "quick_note",
            "translation",
            "style_pack",
            "voice_edit" -> applyVisualState(OverlayVisualState.Processing, swipePreview = true)
            "cancel" -> applyVisualState(OverlayVisualState.Error, swipePreview = true)
            else -> Unit
        }
    }

    private fun commitSwipe(direction: SwipeDirection) {
        if (nativeCapture != null) {
            val binding = nativeBinding ?: return
            if (!binding.active || nativeMirrorSession != null) return
            when (gestureAction(direction)) {
                "quick_note" -> endNative(quickNote = true)
                "translation" -> endNative(translation = true)
                "cancel" -> endNative(cancel = true)
                "style_pack", "voice_edit" -> {
                    val action = if (gestureAction(direction) == "style_pack") "style" else "voice_edit"
                    val command = binding.auxiliary(action)
                    if (command != null) sendNative(command)
                    else showToast("录音尚未就绪，此手势未执行；仍可取消")
                }
            }
            return
        }
        if (recording && !overlayControlsOwned()) return
        Log.i(TAG, "commit swipe direction=$direction recording=$recording processing=$processing")
        when (gestureAction(direction)) {
            "quick_note" -> stopQuickNoteFromOverlay()
            "translation" -> stopRecordingFromOverlay(translation = true)
            "style_pack" -> {
                switchStylePackFromOverlay()
                if (recording) stopRecordingFromOverlay()
            }
            "voice_edit" -> finalizeVoiceEditFromOverlay()
            "cancel" -> cancelRecordingFromOverlay(direction)
            else -> Unit
        }
    }

    private fun cancelRecordingFromOverlay(direction: SwipeDirection) {
        if (nativeCapture != null) { if (gestureAction(direction) == "cancel") endNative(cancel = true); return }
        if (!recording || !overlayControlsOwned() || gestureAction(direction) != "cancel") {
            return
        }
        try {
            val sessionId = sessionOwnership.boundSessionId()
            if (sessionId != null) {
                OpenLessNative.nativeCancelDictationSession(sessionId)
            } else {
                OpenLessNative.nativeCancelDictation()
            }
            recording = false
            processing = true
            longPressRecording = false
            setArmed(false)
            applyVisualState(OverlayVisualState.Processing)
            Log.i(TAG, "recording cancellation pending from overlay direction=$direction")
        } catch (error: Throwable) {
            Log.w(TAG, "cancel dictation bridge unavailable", error)
            applyVisualState(OverlayVisualState.Error)
            showToast("语音服务未就绪，请打开 OpenLess 后重试")
        }
    }

    private fun switchStylePackFromOverlay() {
        if (nativeCapture != null) { nativeBinding?.auxiliary("style")?.let { sendNative(it) }; return }
        try {
            OpenLessNative.nativeSwitchStylePack()
            setArmed(false)
        } catch (error: Throwable) {
            Log.w(TAG, "switch style pack bridge unavailable", error)
            applyVisualState(OverlayVisualState.Error)
            showToast("语音服务未就绪，请打开 OpenLess 后重试")
        }
    }

    private fun finalizeVoiceEditFromOverlay() {
        if (nativeCapture != null) { nativeBinding?.auxiliary("voice_edit")?.let { sendNative(it) }; return }
        if (!recording || !overlayControlsOwned()) return
        acceptLegacyOwnedFrames = true
        try {
            OpenLessNative.nativeFinalizeVoiceEditFromOverlay()
            recording = false
            processing = true
            setArmed(false)
            applyVisualState(OverlayVisualState.Processing)
        } catch (error: Throwable) {
            releaseOverlayOwnership()
            Log.w(TAG, "finalize voice edit bridge unavailable", error)
            processing = false
            applyVisualState(OverlayVisualState.Recording)
            showToast("语音服务未就绪，请打开 OpenLess 后重试")
        }
    }

    private fun abortRecordingStart(startId: Int) {
        if (nativeCapture != null) { revokeNativeRoot(); stopSelf(startId); return }
        val owned = sessionOwnership.owned
        if (!owned) {
            releaseOverlayOwnership()
            recording = false
            processing = false
            stopSelf(startId)
            return
        }
        val ownedSessionId = sessionOwnership.boundSessionId()
        val pendingStartGeneration = activeStartGeneration
        recording = true
        processing = false
        applyVisualState(OverlayVisualState.Error)
        try {
            if (ownedSessionId != null) {
                OpenLessNative.nativeCancelDictationSession(ownedSessionId)
            } else {
                OpenLessNative.nativeCancelDictationStart(pendingStartGeneration)
            }
        } catch (error: Throwable) {
            Log.w(TAG, "cancel dictation after foreground failure", error)
            showToast("语音取消失败，可重试取消")
        }
    }

    private fun beginDictationFromOverlay(translation: Boolean = false) {
        if (nativeCapture != null) { beginNative(translation); return }
        try {
            val startGeneration = nextStartGeneration + 1L
            nextStartGeneration = startGeneration
            activeStartGeneration = startGeneration
            if (translation) {
                OpenLessNative.nativeStartDictationWithTranslation(true, startGeneration)
            } else {
                OpenLessNative.nativeStartDictation(startGeneration)
            }
            currentFrameSessionId = null
            sessionOwnership.markStarted()
            armStartTimeout(startGeneration)
            recording = true
            processing = false
            setArmed(false)
            applyVisualState(OverlayVisualState.Recording)
        } catch (error: Throwable) {
            releaseOverlayOwnership()
            Log.w(TAG, "start dictation bridge unavailable", error)
            demoteFromRecordingForeground()
            recording = false
            processing = false
            applyVisualState(OverlayVisualState.Error)
            showToast("语音服务未就绪，请打开 OpenLess 后重试")
        }
    }

    private fun startRecordingFromOverlay(translation: Boolean = false) {
        if (nativeCapture != null) { if (showOverlay()) beginNative(translation); return }
        if (!showOverlay()) {
            return
        }
        if (tryPromoteRecordingForeground()) {
            beginDictationFromOverlay(translation)
            return
        }
        applyVisualState(OverlayVisualState.Error)
    }

    private fun stopRecordingFromOverlay(translation: Boolean = false) {
        if (nativeCapture != null) { endNative(translation = translation); return }
        if (!overlayControlsOwned()) return
        try {
            recording = false
            processing = true
            applyVisualState(OverlayVisualState.Processing)
            val sessionId = sessionOwnership.boundSessionId()
            if (sessionId != null) {
                OpenLessNative.nativeStopDictationWithSession(sessionId, translation, false, false)
            } else if (translation) {
                OpenLessNative.nativeStopDictationWithTranslation(true)
            } else {
                OpenLessNative.nativeStopDictation()
            }
        } catch (error: Throwable) {
            Log.w(TAG, "stop dictation bridge unavailable", error)
            recording = true
            processing = false
            applyVisualState(OverlayVisualState.Error)
            showToast("语音停止失败，可重试")
        }
    }

    private fun demoteFromRecordingForeground() {
        if (nativeCapture != null) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } else {
            @Suppress("DEPRECATION") stopForeground(true)
        }
    }

    private fun stopQuickNoteFromOverlay() {
        if (nativeCapture != null) { endNative(quickNote = true); return }
        if (!overlayControlsOwned()) return
        try {
            recording = false
            processing = true
            applyVisualState(OverlayVisualState.Processing)
            val sessionId = sessionOwnership.boundSessionId()
            if (sessionId != null) {
                OpenLessNative.nativeStopDictationWithSession(sessionId, false, false, true)
            } else {
                OpenLessNative.nativeStopDictationAsQuickNote()
            }
        } catch (error: Throwable) {
            Log.w(TAG, "stop quick note bridge unavailable", error)
            recording = true
            processing = false
            applyVisualState(OverlayVisualState.Error)
            showToast("语音停止失败，可重试")
        }
    }

    private fun tryPromoteRecordingForeground(): Boolean {
        if (nativeCapture != null) return false
        if (
            checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
                PackageManager.PERMISSION_GRANTED
        ) {
            showToast("请先授予麦克风权限")
            return false
        }
        val notification = buildNotification("录音中")
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE,
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
            true
        } catch (error: SecurityException) {
            Log.w(TAG, "microphone foreground service not allowed from current state", error)
            showToast("系统限制后台录音，请在 OpenLess 内开始")
            false
        }
    }

    private fun buildNotification(contentText: String): Notification {
        val channelId = "openless_overlay"
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            nm.createNotificationChannel(
                NotificationChannel(
                    channelId,
                    "OpenLess Overlay",
                    NotificationManager.IMPORTANCE_LOW,
                )
            )
        }
        return Notification.Builder(this, channelId)
            .setContentTitle("OpenLess")
            .setContentText(contentText)
            .setSmallIcon(R.mipmap.ic_launcher)
            .build()
    }

    private fun circleDrawable(color: Int, strokeColor: Int, strokeWidth: Int): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(color)
            setStroke(strokeWidth, strokeColor)
        }
    }

    private fun overlaySize(): Int {
        val root = rootView
        val measured = maxOf(root?.width ?: 0, root?.height ?: 0)
        return measured.takeIf { it > 0 } ?: dp(OpenLessAndroidPreferences.overlaySizeDp(this))
    }

    private fun clampToScreen(params: WindowManager.LayoutParams) {
        val iconSize = overlaySize()
        val margin = dp(8)
        val maxX = (resources.displayMetrics.widthPixels - iconSize - margin).coerceAtLeast(margin)
        val maxY = (resources.displayMetrics.heightPixels - iconSize - margin).coerceAtLeast(margin)
        params.x = params.x.coerceIn(margin, maxX)
        params.y = params.y.coerceIn(margin, maxY)
    }

    private fun loadSavedPosition(): Pair<Int, Int> {
        val prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE)
        val defaultX = dp(24)
        val defaultY = dp(120)
        val x = prefs.getInt(PREF_KEY_X, defaultX)
        val y = prefs.getInt(PREF_KEY_Y, defaultY)
        return x to y
    }

    private fun savePosition(x: Int, y: Int) {
        getSharedPreferences(PREFS_NAME, MODE_PRIVATE)
            .edit()
            .putInt(PREF_KEY_X, x)
            .putInt(PREF_KEY_Y, y)
            .apply()
    }

    private fun isTapActivationMode(): Boolean {
        return OpenLessAndroidPreferences.overlayActivationMode(this) == "tap"
    }

    private fun showToast(message: String) {
        OpenLessNativeNotice.makeText(this, message, Toast.LENGTH_SHORT).show()
    }

    private fun dp(value: Int): Int {
        return (value * resources.displayMetrics.density).toInt()
    }

    private fun diagnosticsSnapshot(): OverlayDiagnostics = withOverlayLock {
        val roots = synchronized(overlayRoots) { overlayRoots.toList() }
        val root = roots.lastOrNull()
        val params = (root?.layoutParams as? WindowManager.LayoutParams) ?: layoutParams
        val widthPx = root?.width?.takeIf { it > 0 } ?: params?.width?.takeIf { it > 0 } ?: 0
        val heightPx = root?.height?.takeIf { it > 0 } ?: params?.height?.takeIf { it > 0 } ?: 0
        val density = resources.displayMetrics.density.coerceAtLeast(0.1f)
        OverlayDiagnostics(
            visible = roots.isNotEmpty() && root?.isAttachedToWindow == true,
            rootCount = roots.size,
            x = params?.x ?: 0,
            y = params?.y ?: 0,
            widthPx = widthPx,
            heightPx = heightPx,
            widthDp = widthPx / density,
            heightDp = heightPx / density,
        )
    }

    private inline fun <T> withOverlayLock(block: () -> T): T {
        return synchronized(overlayLock) {
            block()
        }
    }

    private data class VisualStyle(
        val alpha: Float,
        val fill: Int,
        val stroke: Int,
        val strokeWidth: Int,
        val enabled: Boolean,
    )


    private enum class SwipeDirection {
        Left,
        Right,
        Up,
        Down,
    }

    companion object {
        private val nativeIdentities = AtomicLong(0)
        private fun nextNativeIdentity(): Long {
            while (true) {
                val old = nativeIdentities.get()
                check(old < Long.MAX_VALUE) { "Overlay request identity exhausted" }
                if (nativeIdentities.compareAndSet(old, old + 1)) return old + 1
            }
        }

        const val ACTION_SHOW = "com.openless.app.overlay.SHOW"
        const val ACTION_HIDE = "com.openless.app.overlay.HIDE"
        const val ACTION_REPLACE_OVERLAY = "com.openless.app.overlay.REPLACE_OVERLAY"
        const val ACTION_REFRESH_LAYOUT = "com.openless.app.overlay.REFRESH_LAYOUT"
        const val ACTION_TOGGLE_EXPAND = "com.openless.app.overlay.TOGGLE_EXPAND"
        const val ACTION_START_RECORDING = "com.openless.app.overlay.START_RECORDING"
        const val ACTION_KEYBOARD_CHANGED = "com.openless.app.overlay.KEYBOARD_CHANGED"
        const val EXTRA_KEYBOARD_VISIBLE = "keyboard_visible"
        const val EXTRA_KEYBOARD_TOP = "keyboard_top"
        const val EXTRA_KEYBOARD_BOTTOM = "keyboard_bottom"
        private const val DEFAULT_ICON_SIZE_DP = 72
        private const val MIN_ICON_IMAGE_SIZE_DP = 32
        private const val ICON_PADDING_DP = 12
        private const val DRAG_SLOP_PX = 8
        private const val SWIPE_THRESHOLD_DP = 56
        private const val SWIPE_VERTICAL_RATIO = 0.6f
        private const val PREFS_NAME = "openless_overlay"
        private const val PREF_KEY_X = "overlay_x"
        private const val PREF_KEY_Y = "overlay_y"
        private const val NOTIFICATION_ID = 42001
        private const val TAG = "OpenLessOverlayService"

        private val overlayLock = Any()
        private val overlayRoots = mutableListOf<FrameLayout>()

        @Volatile
        var instance: OpenLessOverlayService? = null
            private set

        /** Read-only diagnostic: geometry and attachment state under the overlay lock. */
        @JvmStatic
        fun overlayDiagnostics(): OverlayDiagnostics = instance?.diagnosticsSnapshot()
            ?: OverlayDiagnostics(false, 0, 0, 0, 0, 0, 0f, 0f)

        /** Read-only diagnostic: true only while an overlay root is attached. */
        @JvmStatic
        fun isOverlayVisible(): Boolean = overlayDiagnostics().visible
    }
}
