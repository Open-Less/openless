package com.openless.app

import android.content.Context
import android.view.MotionEvent
import android.view.ViewConfiguration
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.setViewTreeLifecycleOwner
import androidx.savedstate.SavedStateRegistryController
import androidx.savedstate.SavedStateRegistryOwner
import androidx.savedstate.setViewTreeSavedStateRegistryOwner
import com.openless.app.mainui.compose.designsystem.OpenLessAccessibilityPreferences
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessOverlayControl
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.designsystem.currentReducedMotion
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal data class BallFrame(
    val visual: OverlayVisualState = OverlayVisualState.Idle,
    val available: Boolean = false,
    val activeRequestId: Long? = null,
    val tapMode: Boolean = true,
    val expanded: Boolean = false,
) {
    val active get() = activeRequestId != null
    val mayExpand get() = available && !active && !expanded &&
        (visual == OverlayVisualState.Idle || visual == OverlayVisualState.Error)
    val mayClick get() = available && (active || tapMode)

    fun visualFeedback(zh: Boolean): Pair<String, String> = when (visual) {
        OverlayVisualState.Idle -> "mic" to if (zh) "待机" else "Idle"
        OverlayVisualState.Armed -> "clock" to if (zh) "准备中" else "Starting"
        OverlayVisualState.Recording -> "audio-lines" to if (zh) "录音中" else "Recording"
        OverlayVisualState.Processing -> "hourglass" to if (zh) "处理中" else "Processing"
        OverlayVisualState.Error -> "circle-x" to if (zh) "出错或取消" else "Error or cancellation"
    }

    fun release(approved: Boolean, held: Boolean): Release = when {
        expanded -> Release.Close
        !approved || !tapMode || !available -> Release.Ignore
        held && mayExpand -> Release.Expand
        else -> Release.Voice
    }
    enum class Release { Ignore, Voice, Expand, Close }
}

/** Read once in the control's physical anchor order; locale changes need no preference read. */
internal class OverlaySwipeGuide(actionFor: (String) -> String) {
    private data class Hint(val icon: String, val zh: String, val en: String)

    private val hints = listOf(
        hint("上", "Up", actionFor("up")),
        hint("左", "Left", actionFor("left")),
        hint("右", "Right", actionFor("right")),
        hint("下", "Down", actionFor("down")),
    )

    val legend get() = hints.map { it.icon }
    fun status(zh: Boolean) = hints.joinToString { if (zh) it.zh else it.en }

    private fun hint(zh: String, en: String, action: String): Hint {
        fun entry(icon: String, chinese: String, english: String) =
            Hint(icon, "$zh: $chinese", "$en: $english")
        return when (action) {
            "translation" -> entry("languages", "翻译", "Translate")
            "cancel" -> entry("ban", "取消", "Cancel")
            "quick_note" -> entry("notebook-pen", "速记", "Quick note")
            "style_pack" -> entry("palette", "风格", "Style")
            // The overlay producer accepts style but rejects voice_edit, even when bound.
            "voice_edit" -> entry("pencil-off", "语音编辑不可用", "Voice edit unavailable")
            else -> entry("minus", "无", "None")
        }
    }
}

/** One owner per attached window. No Activity, persisted panel, or background sampling. */
internal class ComposeOverlayBall(context: Context) : OverlayBallWindow(context), SavedStateRegistryOwner {
    private val life = LifecycleRegistry(this)
    override val lifecycle: Lifecycle get() = life
    private val registry = SavedStateRegistryController.create(this)
    override val savedStateRegistry get() = registry.savedStateRegistry
    private val scope = MainScope()
    private var disposed = false
    // Bind outside composition: an equal frame after revocation must not reuse
    // callbacks memoized against the previous BallFrame's structural equality.
    internal inner class ButtonBinding(val snapshot: BallFrame) {
        val onClick: () -> Unit = { onButtonClick(snapshot) }
        val onExpand: (() -> Boolean)? = if (snapshot.mayExpand) ({ expandGuide(snapshot) }) else null
        val onCollapse: (() -> Boolean)? = if (snapshot.expanded) {
            discardNativeGesture?.let { owner -> { collapseGuide(this, owner) } }
        } else null
    }

    internal var buttonBinding by mutableStateOf(ButtonBinding(BallFrame()))
        private set
    internal var frame: BallFrame
        get() = buttonBinding.snapshot
        private set(value) {
            // A duplicate projection is not a transition: keep the DOWN identity.
            if (value != buttonBinding.snapshot) buttonBinding = ButtonBinding(value)
        }

    private var guide by mutableStateOf<OverlaySwipeGuide?>(null)
    private var down: BallFrame? = null
    private var readyFrame: BallFrame? = null
    private var gestureRequest: Long? = null
    private var pointerId = MotionEvent.INVALID_POINTER_ID
    private var approved = false
    private var downInside = false
    private var buttonHit = false
    private var gestureOwner: (() -> Unit)? = null
    private var forwarding = false
    override val face = ComposeView(context)

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO // Only the button is actionable.
        isFocusable = false
        registry.performAttach()
        registry.performRestore(null)
        setViewTreeLifecycleOwner(this)
        setViewTreeSavedStateRegistryOwner(this)
        life.currentState = Lifecycle.State.CREATED
        face.setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
        face.setContent {
            val reduced = currentReducedMotion()
            val binding = buttonBinding
            val snapshot = binding.snapshot
            val zh = LocalConfiguration.current.locales[0].language == "zh"
            fun t(c: String, e: String) = if (zh) c else e
            val (glyph, status) = snapshot.visualFeedback(zh)
            val swipeGuide = guide
            val label = when {
                snapshot.expanded -> t("收起录音滑动手势配置", "Close configured swipe guide")
                !snapshot.available -> t("语音控制不可用", "Voice control unavailable")
                snapshot.active -> t("停止录音", "Stop recording")
                snapshot.tapMode -> t("点按录音，长按查看滑动手势", "Tap to record, hold for swipe guide")
                else -> t("按住录音，无障碍点击查看滑动手势", "Hold to record, accessibility click for swipe guide")
            }
            val appearance = OpenLessAppearance(dark = isSystemInDarkTheme(),
                accessibility = OpenLessAccessibilityPreferences(reduceMotion = reduced))
            OpenLessTheme(OpenLessMochiAdapter.tokens(appearance, backdropAvailable = false)) {
                OpenLessOverlayControl(
                    label = label, symbol = glyph, expanded = snapshot.expanded,
                    status = if (!snapshot.expanded) status else swipeGuide?.status(zh).orEmpty(),
                    alert = snapshot.visual == OverlayVisualState.Error || snapshot.visual == OverlayVisualState.Recording,
                    enabled = snapshot.expanded || snapshot.mayClick || snapshot.mayExpand,
                    legend = swipeGuide?.legend.orEmpty(),
                    onExpand = binding.onExpand,
                    onCollapse = binding.onCollapse,
                    onClick = binding.onClick,
                )
            }
        }
    }

    private fun live(snapshot: BallFrame) = !disposed && isAttachedToWindow && isEnabled && frame === snapshot

    private fun livePress(start: BallFrame) = gestureOwner != null && gestureOwner === discardNativeGesture &&
        (live(start) || readyFrame?.let(::live) == true)

    internal fun onButtonClick(snapshot: BallFrame) {
        val start = down
        if (start?.active == true || !live(snapshot)) return
        if (start != null && approved) {
            // Preserve the fork's existing edge tolerance, but never toggle voice
            // from inside child dispatch. A repeated callback is still one hit.
            if (snapshot === start && livePress(start)) buttonHit = true
            return
        }
        when {
            snapshot.expanded -> frame = snapshot.copy(expanded = false)
            !snapshot.tapMode && snapshot.mayExpand -> expandGuide(snapshot)
            snapshot.mayClick && start == null -> performClick()
        }
    }

    private fun collapseGuide(binding: ButtonBinding, owner: () -> Unit): Boolean {
        val panel = binding.snapshot
        if (binding !== buttonBinding || owner !== discardNativeGesture || !live(panel) ||
            !panel.expanded || !panel.available) return false
        // Preserve the click gate's press arbitration, but never dispatch a voice click.
        val start = down
        if (start?.active == true || (start != null && approved)) return false
        frame = panel.copy(expanded = false)
        return true
    }

    private fun expandGuide(snapshot: BallFrame): Boolean {
        if (!live(snapshot) || !snapshot.mayExpand) return false
        val panel = snapshot.copy(expanded = true)
        guide = null
        frame = panel
        val app = context.applicationContext
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                OverlaySwipeGuide { OpenLessAndroidPreferences.overlayGestureAction(app, it) }
            }
            if (live(panel)) guide = result
        }
        return true
    }

    override fun configure(tapMode: Boolean) {
        if (!disposed && tapMode != frame.tapMode) frame = frame.copy(tapMode = tapMode, expanded = false)
    }

    override fun render(state: OverlayVisualState, available: Boolean, activeRequestId: Long?) {
        if (disposed) return
        val previous = frame
        val next = BallFrame(state, available, activeRequestId, previous.tapMode)
        frame = next.copy(expanded = previous.expanded && next.mayExpand)
        // Allow exactly the direct ready edge. Any intervening frame (including
        // temporary unavailability) breaks reference continuity for this press.
        if (previous === down && previous.visual == OverlayVisualState.Armed &&
            state == OverlayVisualState.Recording && previous.available && available &&
            previous.tapMode && !previous.expanded && activeRequestId != null &&
            previous.activeRequestId == activeRequestId) {
            readyFrame = frame
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (!disposed) life.currentState = Lifecycle.State.RESUMED
    }

    override fun onDetachedFromWindow() {
        disposeFace()
        super.onDetachedFromWindow()
    }

    override fun disposeFace() {
        if (disposed) return
        disposed = true
        frame = BallFrame()
        resetGesture()
        scope.cancel()
        face.disposeComposition()
        life.currentState = Lifecycle.State.DESTROYED
        setViewTreeLifecycleOwner(null)
        setViewTreeSavedStateRegistryOwner(null)
    }

    // Native OnTouchListener keeps drag, press-to-talk and swipe arbitration. The child
    // gets press feedback but only an approved tap gets a real UP. Never replay a DOWN.
    override fun onInterceptTouchEvent(ev: MotionEvent) = true
    override fun approveTap() { approved = true }

    // The candidate face fills the window, including the legacy icon padding.
    private fun insideBall(event: MotionEvent) =
        event.x >= 0f && event.x < width && event.y >= 0f && event.y < height

    private fun resetGesture() {
        down = null
        readyFrame = null
        gestureRequest = null
        pointerId = MotionEvent.INVALID_POINTER_ID
        gestureOwner = null
        approved = false
        downInside = false
        buttonHit = false
        forwarding = false
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (disposed || !isAttachedToWindow) return true
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) dispatchNativeTouch?.invoke(event)
        if (action == MotionEvent.ACTION_DOWN) {
            resetGesture()
            down = frame
            downInside = insideBall(event)
            pointerId = event.getPointerId(0)
            gestureOwner = discardNativeGesture
            forwarding = frame.expanded || (frame.tapMode && frame.mayClick)
        }
        val start = down ?: return true
        // A preview can change the frame during a valid swipe. Only the original
        // binding may finish it; never send a synthetic session CANCEL to the service.
        val interrupted = gestureOwner == null || gestureOwner !== discardNativeGesture ||
            (action != MotionEvent.ACTION_DOWN && gestureRequest != frame.activeRequestId) ||
            (action != MotionEvent.ACTION_CANCEL && event.getPointerId(0) != pointerId) ||
            event.pointerCount > 1 || action == MotionEvent.ACTION_POINTER_DOWN ||
            action == MotionEvent.ACTION_POINTER_UP
        if (action == MotionEvent.ACTION_POINTER_DOWN || action == MotionEvent.ACTION_POINTER_UP ||
            (action != MotionEvent.ACTION_CANCEL && !interrupted)) {
            dispatchNativeTouch?.invoke(event)
        }
        if (action == MotionEvent.ACTION_CANCEL && !interrupted && start.active && livePress(start)) {
            cancelNativeRecording?.invoke()
        }
        if (!start.expanded) {
            if (interrupted) gestureOwner?.invoke() else super.dispatchTouchEvent(event)
        }
        // Press-to-talk may create its request synchronously inside native DOWN.
        if (action == MotionEvent.ACTION_DOWN) gestureRequest = frame.activeRequestId
        val up = action == MotionEvent.ACTION_UP
        val cancel = action == MotionEvent.ACTION_CANCEL
        val valid = !interrupted && !cancel && livePress(start)
        val release = if (up && valid) start.release(approved,
            event.eventTime - event.downTime >= ViewConfiguration.getLongPressTimeout().toLong())
            else BallFrame.Release.Ignore
        approved = release == BallFrame.Release.Voice
        if (forwarding) {
            if (!valid || (up && release != BallFrame.Release.Voice && release != BallFrame.Release.Close)) {
                forwarding = false
                val stop = MotionEvent.obtain(event)
                try {
                    stop.action = MotionEvent.ACTION_CANCEL
                    face.dispatchTouchEvent(stop)
                } finally { stop.recycle() }
            } else face.dispatchTouchEvent(event)
        }
        if (interrupted || up || cancel) {
            // ButtonCore can yield even on UP without a MOVE. Recover a missing
            // start only inside the ball; native stops keep their swipe policy.
            // Recheck after feedback and consume the press before toggling voice.
            val voice = release == BallFrame.Release.Voice && approved && down === start &&
                gestureRequest == start.activeRequestId && livePress(start) &&
                (start.active || buttonHit || (downInside && insideBall(event)))
            resetGesture()
            if (voice) performClick()
            if (release == BallFrame.Release.Expand) expandGuide(start)
        }
        return true
    }
}
