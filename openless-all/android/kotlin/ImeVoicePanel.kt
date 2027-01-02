package com.openless.app

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.min

// The shared keyboard is also compiled by the Views-only host. Its optional
// control slot deliberately knows nothing about Compose or the standalone app.
internal data class ImeVoiceActions(
    val epoch: Long,
    val requestId: Long,
    val canStart: Boolean,
    val canFinish: Boolean,
    val canCancel: Boolean,
    val mode: ImeVoiceMode,
) {
    val enabled: Boolean get() = canStart || canFinish

    fun accepts(gesture: ImeVoiceGesture): Boolean = when (gesture) {
        ImeVoiceGesture.CANCEL -> canCancel
        ImeVoiceGesture.REVIEW_CLOUD -> canFinish && mode == ImeVoiceMode.CLOUD_NOTE
        else -> enabled
    }
}

internal data class ImeVoiceControlState(
    val actions: ImeVoiceActions,
    val label: String,
    val processingLabel: String?,
    val level: Float?,
    val dark: Boolean,
    val english: Boolean,
)

internal abstract class ImeVoiceControls(context: Context) : FrameLayout(context) {
    abstract fun render(state: ImeVoiceControlState)
}

internal fun resolveVoiceGesture(
    dx: Float, dy: Float, threshold: Float, recording: Boolean, cloud: Boolean,
): ImeVoiceGesture? {
    val horizontal = abs(dx)
    val vertical = abs(dy)
    return when {
        horizontal < threshold && vertical < threshold -> ImeVoiceGesture.TAP
        vertical >= horizontal && dy < 0f -> if (recording && cloud) ImeVoiceGesture.REVIEW_CLOUD else ImeVoiceGesture.RAW
        vertical >= horizontal && dy > 0f -> if (recording) ImeVoiceGesture.CANCEL else null
        dx < 0f -> ImeVoiceGesture.QUICK_NOTE
        else -> ImeVoiceGesture.CLOUD_NOTE
    }
}

internal class ImeVoicePanel(
    context: Context,
    private val palette: ImePalette,
    header: View,
    private val englishUi: Boolean,
    private val dark: Boolean,
    private val onVoiceGesture: (ImeVoiceGesture) -> Unit,
    private val onUndo: () -> Unit,
    private val onEdit: () -> Unit,
    private val onEnter: () -> Unit,
    private val onBackspace: () -> Unit,
    private val onAt: () -> Unit,
    private val onRestart: () -> Unit,
    private val onFeedback: () -> Unit = {},
    interactionPolicy: ImeInteractionPolicy = ImeInteractionPolicy.DEFAULT,
) : LinearLayout(context) {

    val status: TextView
    val modeHint: TextView
    val warning: TextView
    val voiceButton: ImeVoiceButton
    val undo: TextView
    val edit: TextView
    val resultRow: LinearLayout
    val cancel: TextView

    private val body: FrameLayout
    private val modeHintRow: LinearLayout
    private val handler = Handler(Looper.getMainLooper())
    private var policy = interactionPolicy
    private var backspaceRepeating = false
    private var backspacePressed = false
    private var suppressFooterClickFeedback = false
    private val footerKeys = ArrayList<TextView>()
    private val modeKeys = ArrayList<TextView>()
    private var controls: ImeVoiceControls? = null

    companion object {
        // Only a stateless constructor is installed, never an IME or Activity instance.
        var controlFactory: ((Context, (ImeVoiceGesture) -> Unit) -> ImeVoiceControls)? = null
    }

    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)

        addView(header, LayoutParams(LayoutParams.MATCH_PARENT, dp(40)))

        status = textView("", 13f, palette.secondaryText).apply {
            contentDescription = if (englishUi) "Voice status" else "语音状态"
        }
        addView(status, LayoutParams(LayoutParams.MATCH_PARENT, dp(30)))

        modeHint = textView(defaultModeHint(), 11f, palette.secondaryText)
        modeHintRow = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER
            addView(modeHint, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        }
        addView(modeHintRow, LayoutParams(LayoutParams.MATCH_PARENT, dp(22)))

        val chips = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER
            setPadding(dp(8), dp(2), dp(8), dp(2))
        }
        fun chipParams() = LayoutParams(LayoutParams.WRAP_CONTENT, dp(28)).apply {
            marginStart = dp(4)
            marginEnd = dp(4)
        }
        chips.addView(modeChip(if (englishUi) "RAW" else "RAW") { onVoiceGesture(ImeVoiceGesture.RAW) }, chipParams())
        chips.addView(modeChip(if (englishUi) "Quick note" else "速记") {
            onVoiceGesture(ImeVoiceGesture.QUICK_NOTE)
        }, chipParams())
        chips.addView(modeChip(if (englishUi) "Cloud note" else "云笔记") {
            onVoiceGesture(ImeVoiceGesture.CLOUD_NOTE)
        }, chipParams())
        cancel = chip(if (englishUi) "Cancel" else "取消") { onVoiceGesture(ImeVoiceGesture.CANCEL) }
        cancel.contentDescription = if (englishUi) "Cancel dictation" else "取消听写"
        cancel.isEnabled = false
        cancel.alpha = 0.4f
        chips.addView(cancel, chipParams())
        addView(chips, LayoutParams(LayoutParams.MATCH_PARENT, dp(34)))

        body = FrameLayout(context)
        voiceButton = ImeVoiceButton(context, palette, onVoiceGesture).apply {
            contentDescription = if (englishUi) "Voice input" else "语音输入"
        }
        body.addView(
            voiceButton,
            FrameLayout.LayoutParams(dp(150), dp(150), Gravity.CENTER),
        )

        warning = textView(defaultWarning(), 12f, palette.error).apply {
            gravity = Gravity.CENTER
            visibility = GONE
            isClickable = true
            isFocusable = true
            setPadding(dp(8), dp(2), dp(8), dp(2))
            contentDescription = defaultWarning()
            setOnClickListener { onRestart() }
        }
        body.addView(
            warning,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP or Gravity.CENTER_HORIZONTAL,
            ),
        )

        undo = actionText(if (englishUi) "Undo" else "撤销", onUndo)
        edit = actionText(if (englishUi) "Edit" else "编辑", onEdit)
        resultRow = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER
            visibility = GONE
            setPadding(dp(8), dp(2), dp(8), dp(2))
            background = GradientDrawable().apply {
                cornerRadius = dp(14).toFloat()
                setColor(palette.auxiliary)
            }
            addView(undo, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
            addView(edit, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        }
        body.addView(
            resultRow,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL,
            ),
        )
        addView(body, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))

        val footer = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER
            setPadding(dp(6), dp(3), dp(6), dp(3))
        }
        footer.addView(footerKey("@", onAt, repeatOnHold = false), footerParams(1f))
        footer.addView(
            footerKey(if (englishUi) "Enter" else "换行", onEnter, repeatOnHold = false),
            footerParams(1.6f),
        )
        footer.addView(
            footerKey("⌫", onBackspace, repeatOnHold = true),
            footerParams(1.6f),
        )
        addView(footer, LayoutParams(LayoutParams.MATCH_PARENT, dp(46)))

        body.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> resizeVoiceButton() }
        resultRow.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> resizeVoiceButton() }
        warning.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> resizeVoiceButton() }
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        // 220dp 级别的小屏：收起提示行，把高度让给中心按钮，避免与 footer 重叠。
        val compact = height < dp(300)
        val wanted = if (compact) View.GONE else View.VISIBLE
        if (modeHintRow.visibility != wanted) {
            modeHintRow.visibility = wanted
            requestLayout()
        }
        resizeVoiceButton()
    }

    private fun resizeVoiceButton() {
        val bodyHeight = body.height
        if (bodyHeight <= 0) return
        val resultHeight = if (resultRow.visibility == View.VISIBLE) resultRow.height else 0
        val warningHeight = if (warning.visibility == View.VISIBLE) warning.height else 0
        val available = bodyHeight - dp(8) - resultHeight - warningHeight
        controls?.let { slot ->
            val params = slot.layoutParams as FrameLayout.LayoutParams
            if (params.topMargin != warningHeight || params.bottomMargin != resultHeight) {
                params.topMargin = warningHeight
                params.bottomMargin = resultHeight
                slot.layoutParams = params
            }
            return
        }
        val size = available.coerceIn(0, dp(190))
        if (size <= 0) return
        val params = voiceButton.layoutParams as? FrameLayout.LayoutParams ?: return
        if (params.width != size || params.height != size) {
            params.width = size
            params.height = size
            voiceButton.layoutParams = params
        }
    }

    // Called after the service has projected ownership, permission and label.
    // onStartInputView also renders a cached keyboard, including after rollback.
    fun renderControls(
        epoch: Long, requestId: Long, snapshot: ImeVoiceUiSnapshot,
        canFinish: Boolean, processingLabel: String?, capture: Boolean, label: String,
    ) {
        val factory = controlFactory
        if (factory == null) {
            val old = controls ?: return
            controls = null
            body.removeView(old)
            body.addView(voiceButton, 0)
            cancel.visibility = VISIBLE
            status.contentDescription = if (englishUi) "Voice status" else "语音状态"
            warning.contentDescription = defaultWarning()
            resizeVoiceButton()
            return
        }
        val slot = controls ?: factory(context, onVoiceGesture).also {
            controls = it
            body.removeView(voiceButton)
            cancel.visibility = GONE
            // Let the TextViews announce the actual status and recovery action.
            status.contentDescription = null
            warning.contentDescription = null
            body.addView(it, 0, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
            resizeVoiceButton()
        }
        slot.render(ImeVoiceControlState(
            actions = ImeVoiceActions(epoch, requestId, snapshot.canStart, canFinish, snapshot.canCancel, snapshot.mode),
            label = label.take(256),
            processingLabel = processingLabel?.take(256),
            level = snapshot.audioLevel.takeIf { capture },
            dark = dark,
            english = englishUi,
        ))
    }

    fun renderAvailability(
        recording: Boolean,
        processing: Boolean,
        cancellable: Boolean = recording || processing,
        canUseVoiceModes: Boolean = recording || !processing,
    ) {
        cancel.isEnabled = cancellable
        modeKeys.forEach { key ->
            if (!canUseVoiceModes) { key.isPressed = false; key.cancelPendingInputEvents() }
            key.isEnabled = canUseVoiceModes
            key.alpha = if (canUseVoiceModes) 1f else 0.4f
        }
        val editingAllowed = !recording && !processing
        if (!editingAllowed) stopBackspaceRepeat()
        footerKeys.forEach { key ->
            key.isEnabled = editingAllowed
            key.isPressed = false
            key.alpha = if (editingAllowed) 1f else 0.4f
        }
        cancel.alpha = if (cancel.isEnabled) 1f else 0.4f
        voiceButton.contentDescription = when {
            recording -> if (englishUi) "Finish dictation" else "结束听写"
            processing -> if (englishUi) "Processing dictation" else "正在处理听写"
            else -> if (englishUi) "Start dictation" else "开始听写"
        }
    }

    /** 下发统一互动策略：值变化时先中止旧 repeat/按下态；相同值不影响进行中的交互。 */
    fun applyInteractionPolicy(policy: ImeInteractionPolicy) {
        if (policy == this.policy) return
        stopBackspaceRepeat()
        footerKeys.forEach { key ->
            key.isPressed = false
            key.cancelPendingInputEvents()
        }
        suppressFooterClickFeedback = false
        this.policy = policy
    }

    private fun defaultModeHint(): String = if (englishUi) {
        "Swipe ↑ RAW · ← Quick note · → Cloud · ↓ Cancel"
    } else {
        "上滑 RAW · 左滑速记 · 右滑云笔记 · 下滑取消"
    }

    private fun defaultWarning(): String = if (englishUi) {
        "Voice unavailable. Tap to retry"
    } else {
        "语音暂不可用，点击重试"
    }

    private fun textView(value: String, size: Float, color: Int): TextView = TextView(context).apply {
        text = value
        textSize = size
        gravity = Gravity.CENTER
        setTextColor(color)
        includeFontPadding = false
        maxLines = 1
    }

    private fun modeChip(label: String, action: () -> Unit): TextView = chip(label, action).also { modeKeys += it }

    private fun chip(label: String, action: () -> Unit): TextView = textView(label, 12f, palette.text).apply {
        setPadding(dp(14), 0, dp(14), 0)
        background = GradientDrawable().apply {
            cornerRadius = dp(15).toFloat()
            setColor(palette.auxiliary)
        }
        isClickable = true
        isFocusable = true
        contentDescription = label
        setOnClickListener { action() }
    }

    private fun actionText(label: String, action: () -> Unit): TextView =
        textView(label, 13f, palette.accent).apply {
            setPadding(dp(14), dp(6), dp(14), dp(6))
            isClickable = true
            isFocusable = true
            contentDescription = label
            setOnClickListener { action() }
        }

    private fun footerKey(label: String, action: () -> Unit, repeatOnHold: Boolean): TextView =
        textView(label, 17f, palette.text).apply {
            footerKeys.add(this)
            gravity = Gravity.CENTER
            background = GradientDrawable().apply {
                cornerRadius = dp(6).toFloat()
                setColor(palette.key)
            }
            isClickable = true
            isFocusable = true
            contentDescription = label
            setOnClickListener {
                // 触摸路径的 DOWN 已反馈过（suppress 时不再重复）；无障碍 click 没有 DOWN，这里补一次。
                if (!suppressFooterClickFeedback) onFeedback()
                action()
            }
            setOnTouchListener { view, event ->
                if (!view.isEnabled) return@setOnTouchListener false
                if (event.pointerCount != 1 || event.actionMasked == MotionEvent.ACTION_CANCEL) {
                    stopBackspaceRepeat()
                    view.isPressed = false
                    suppressFooterClickFeedback = false
                    return@setOnTouchListener true
                }
                when (event.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        stopBackspaceRepeat()
                        view.isPressed = true
                        backspacePressed = true
                        backspaceRepeating = false
                        onFeedback()
                        if (repeatOnHold) {
                            handler.postDelayed(backspaceRepeat(action), ViewConfiguration.getLongPressTimeout().toLong())
                        }
                        true
                    }
                    MotionEvent.ACTION_MOVE -> {
                        if (event.x < 0 || event.y < 0 || event.x >= view.width || event.y >= view.height) {
                            stopBackspaceRepeat()
                            view.isPressed = false
                        }
                        true
                    }
                    MotionEvent.ACTION_UP -> {
                        val inside = event.x >= 0 && event.y >= 0 && event.x < view.width && event.y < view.height
                        val commit = backspacePressed && !backspaceRepeating && inside
                        stopBackspaceRepeat()
                        view.isPressed = false
                        if (commit) {
                            suppressFooterClickFeedback = true
                            view.performClick()
                            suppressFooterClickFeedback = false
                        }
                        true
                    }
                    else -> true
                }
            }
        }

    private fun backspaceRepeat(action: () -> Unit): Runnable = object : Runnable {
        override fun run() {
            if (!backspacePressed || !isAttachedToWindow) return
            backspaceRepeating = true
            action()
            onFeedback()
            // 动作可能同步触发宿主 applyInteractionPolicy(不同值)/禁用/隐藏：排期前重新校验。
            if (backspacePressed && isAttachedToWindow && isShown) {
                handler.postDelayed(this, policy.repeatIntervalMs)
            }
        }
    }

    private fun stopBackspaceRepeat() {
        handler.removeCallbacksAndMessages(null)
        backspacePressed = false
        backspaceRepeating = false
    }

    private fun footerParams(weight: Float) = LayoutParams(0, dp(38), weight).apply {
        marginStart = dp(3)
        marginEnd = dp(3)
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    override fun onDetachedFromWindow() {
        stopBackspaceRepeat()
        super.onDetachedFromWindow()
    }
}
