package com.openless.app

import android.animation.ObjectAnimator
import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView

internal class ImeKeyboardHeader(
    context: Context,
    private val palette: ImePalette,
    modeBar: View,
    private val bitmap: Bitmap?,
    onSettings: () -> Unit,
    onKeyboardSettings: () -> Unit,
    private val onModeStep: (Int) -> Unit,
    private val onHide: () -> Unit,
) : LinearLayout(context) {
    private var indicatorView: View? = null
    val indicator: View get() = indicatorView ?: error("ImeKeyboardHeader not initialized")
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private var gesture: ImeGestureSession? = null
    private var dispatchGeneration = 0L
    private var pulse: ObjectAnimator? = null
    private var ready = true

    var onTools: (() -> Unit)? = null
    var onAi: (() -> Unit)? = null
    var onTranslation: (() -> Unit)? = null
    // Use a dedicated square brand asset, never an OEM-masked launcher icon or
    // the nearly white, horizontal wordmark passed by legacy callers.
    private val brandControls = ImeSurfaceHost.controls(context, palette)
    private val modes = modeBar as? ImeModeBar
    private val brandIcon = requireNotNull(context.getDrawable(R.drawable.ime_openless_logo)).mutate()
    private var toolsPopup: android.widget.PopupWindow? = null
    private var expanded = false
    private var allowExpandedChip = false
    private var topLeftHidden = false
    private var logo: TextView? = null
    private val shortcuts = ImeToolbarSlots(context)
    private val hideButton by lazy {
        roundButton("⌄", "关闭键盘") { onHide() }.apply { tag = "ime-toolbar-hide" }
    }
    var onToolbarAction: ((String) -> Unit)? = null
    private var clipboardCapsule: View? = null
    var equationVisible = false
        private set
    var urgentVisible = false
        private set
    fun setClipboardCapsule(text: String?, equation: String? = null, urgent: Boolean = false, paste: () -> Unit) {
        urgentVisible = urgent && !text.isNullOrBlank()
        equationVisible = !text.isNullOrBlank() && equation != null
        clipboardCapsule?.let { removeView(it) }
        clipboardCapsule = null
        if (!text.isNullOrBlank()) {
            fun chip(label: String, id: String) = ImeGraphemePreviewView(context).apply {
                tag = id
                this.text = ImeEmojiText.safe(label.replace('\n', ' '))
                maxLines = 1
                // Width fitting is grapheme- and span-safe; native ellipsize could cut it.
                ellipsize = null
                typeface = Typeface.DEFAULT
                gravity = Gravity.CENTER
                setPadding(dp(8), 0, dp(8), 0)
                textSize = 14f
                setTextColor(palette.text)
                background = GradientDrawable().apply { cornerRadius = dp(16).toFloat(); setColor(palette.key) }
                setOnClickListener { paste() }
            }
            clipboardCapsule = if (equation == null) chip(text, "ime-toolbar-clipboard-capsule") else LinearLayout(context).apply {
                addView(chip(text, "ime-math-result"), LayoutParams(0, -1, 2f))
                addView(chip(equation, "ime-math-equation"), LayoutParams(0, -1, 3f).apply { marginStart = dp(4) })
            }
            addView(clipboardCapsule, indexOfChild(hideButton), LayoutParams(0, dp(32), 1f).apply { setMargins(dp(8), 0, dp(8), 0) })
        }
        updateControls()
    }
    private var candidatesActive = false
    fun setCandidatesActive(value:Boolean) {
        candidatesActive = value
        updateControls()
    }
    private fun updateControls() {
        val candidates = candidatesActive && clipboardCapsule == null
        logo?.visibility = if (topLeftHidden || (candidates && !expanded)) GONE else VISIBLE
        clipboardCapsule?.visibility = if (expanded && !(allowExpandedChip && (equationVisible || urgentVisible))) GONE else VISIBLE
        shortcuts.visibility = when {
            clipboardCapsule?.visibility == VISIBLE -> GONE
            expanded || candidates -> INVISIBLE
            else -> VISIBLE
        }
        hideButton.visibility = if (expanded || candidates) GONE else VISIBLE
    }
    fun setPanelExpanded(value: Boolean, allowChip: Boolean = false) {
        expanded = value
        allowExpandedChip = allowChip
        updateControls()
        logo?.contentDescription = if (value) "收起面板" else "OpenLess 工具"
        logo?.invalidate()
    }

    /** The symbol page owns the whole top strip and does not show the left chevron. */
    fun setTopLeftHidden(hidden: Boolean) {
        if (topLeftHidden == hidden) return
        topLeftHidden = hidden
        updateControls()
    }
    fun refreshToolbar() {
        shortcuts.removeAllViews()
        val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        val visible = ImeToolbarConfig.slots(prefs)
        repeat(ImeToolbarConfig.MAX_VISIBLE) { index ->
            val id = visible.getOrNull(index)
            if (id == null) {
                shortcuts.addView(TextView(context).apply {
                    tag = "ime-toolbar-empty-$index"
                    visibility = INVISIBLE
                    importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
                }, LayoutParams(dp(30), dp(30)))
                return@repeat
            }
            shortcuts.addView(roundButton(id, ImeToolbarConfig.labels.getValue(id)) {
                onToolbarAction?.invoke(id) ?: when(id) { "translation" -> onTranslation?.invoke(); "polish" -> onAi?.invoke(); else -> Unit }
            }.apply { tag = "ime-toolbar-$id" }, LayoutParams(dp(30), dp(30)))
        }
        requestLayout()
    }

    private fun roundButton(symbol: String, description: String, action: () -> Unit) = object : TextView(context) {
        private val iconPaint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
        override fun onDraw(canvas: android.graphics.Canvas) {
            iconPaint.color = currentTextColor
            when {
                symbol == "⌄" -> ImeIcons.chevron(canvas, iconPaint, width/2f, height/2f, width*.52f)
                symbol == "⌘" -> {
                    if (expanded) {
                        val checkpoint = canvas.save()
                        canvas.rotate(180f, width / 2f, height / 2f)
                        iconPaint.color = palette.text
                        ImeIcons.chevron(canvas, iconPaint, width/2f, height/2f, width*.52f)
                        canvas.restoreToCount(checkpoint)
                    }
                    else {
                        val bounds = android.graphics.RectF(0f, 0f, width.toFloat(), height.toFloat())
                        val radius = minOf(width, height) * .22f
                        val save = canvas.save()
                        canvas.clipPath(android.graphics.Path().apply { addRoundRect(bounds, radius, radius, android.graphics.Path.Direction.CW) })
                        brandIcon.setBounds(0, 0, width, height)
                        brandIcon.draw(canvas)
                        // Keep the thin blue dash legible after mdpi downsampling.
                        if (width <= 36) {
                            iconPaint.color = Color.rgb(53, 121, 246)
                            canvas.drawRoundRect(width * .65f, height * .51f - 1.5f,
                                width * .91f, height * .51f + 1.5f, 1f, 1f, iconPaint)
                        }
                        canvas.restoreToCount(save)
                    }
                }
                else -> ImeIcons.toolbar(canvas, iconPaint, symbol, width, height)
            }
        }
    }.apply {
        text = ""
        textSize = 23f
        gravity = Gravity.CENTER
        includeFontPadding = false
        setTextColor(palette.text)
        background = null
        contentDescription = description
        isFocusable = true
        setOnClickListener { action() }
    }

    init {
        orientation = HORIZONTAL
        layoutDirection = View.LAYOUT_DIRECTION_LTR
        gravity = Gravity.CENTER_VERTICAL
        setPadding(dp(22), dp(8), dp(22), dp(8))
        tag = "ime-compact-toolbar"
        gesture = ImeGestureSession(touchSlop)
        // White bubble dropdown (photo_4): quick tools + voice settings, grouped hairlines.
        val menu = ImeToolDropdownMenu(context, palette,
            onTranslation = { runDropdownAction("translation") },
            onPolish = { runDropdownAction("polish") },
            onCamera = { runDropdownAction("camera") },
            onVoice = { runDropdownAction("voice") },
            onVoiceSettings = { toolsPopup?.dismiss(); onKeyboardSettings() },
        )
        val menuButton = roundButton("⌘", "键盘工具 / Keyboard tools") {
            if (onTools != null) onTools?.invoke() else showModeMenu()
        }.apply {
            tag = "ime-toolbar-more"; setTextColor(palette.accent)
            setOnLongClickListener {
                toolsPopup?.dismiss()
                onSettings()
                true
            }
        }
        toolsPopup = android.widget.PopupWindow(menu, dp(DROPDOWN_WIDTH_DP), LayoutParams.WRAP_CONTENT, true).apply {
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT))
            elevation = dp(8).toFloat()
            isOutsideTouchable = true
        }
        logo = menuButton
        addView(menuButton, LayoutParams(dp(30), dp(30)))
        val dot = View(context).apply {
            tag = "ime-backend-link-indicator"
            visibility = GONE
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            background = GradientDrawable().apply { shape = GradientDrawable.OVAL }
        }
        indicatorView = dot
        addView(dot, LayoutParams(0, 0))
        shortcuts.tag = "ime-toolbar-fixed-slots"
        addView(shortcuts, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply { marginStart = dp(12) })
        addView(hideButton, LayoutParams(dp(30), dp(30)))
        refreshToolbar()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val scale = toolbarScale(widthMeasureSpec)
        setPadding((68 * scale).toInt(), 0, (68 * scale).toInt(), 0)
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            val params = child.layoutParams as LayoutParams
            if (child is TextView && child !== clipboardCapsule) {
                params.width = (90 * scale).toInt()
                params.height = (90 * scale).toInt()
                params.marginStart = (if (child === hideButton) 22 * scale else 0f).toInt()
                params.leftMargin = params.marginStart
            }
        }
        (shortcuts.layoutParams as LayoutParams).apply {
            marginStart = (22 * scale).toInt()
            leftMargin = marginStart
        }
        shortcuts.sizeSlots(scale)
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }

    fun showModeMenu() {
        if (isAttachedToWindow) toolsPopup?.showAsDropDown(this, (width - dp(DROPDOWN_WIDTH_DP)).coerceAtLeast(0), dp(2))
    }

    private fun runDropdownAction(id: String) {
        toolsPopup?.dismiss()
        val route = onToolbarAction
        if (route != null) { route(id); return }
        when (id) {
            "translation" -> onTranslation?.invoke()
            "polish" -> onAi?.invoke()
            else -> Unit
        }
    }

    fun renderLink(color: Int, healthy: Boolean) {
        ready = healthy
        val dot = indicatorView ?: return
        (dot.background as GradientDrawable).apply {
            setColor(color)
            setStroke(if (Color.luminance(color) > 0.75 && Color.luminance(palette.surface) > 0.5) dp(1) else 0, palette.separator)
        }
        pulse?.duration = if (ready) 1800L else 900L
        ensurePulse()
    }

    private fun ensurePulse() {
        val dot = indicatorView ?: return
        if (dot.visibility != VISIBLE || !isAttachedToWindow || !isShown || !ValueAnimator.areAnimatorsEnabled()) {
            pulse?.cancel()
            pulse = null
            dot.alpha = 1f
            return
        }
        if (pulse?.isRunning == true) return
        pulse = ObjectAnimator.ofFloat(dot, View.ALPHA, 1f, 0.4f).apply {
            duration = if (ready) 1800L else 900L
            repeatMode = ValueAnimator.REVERSE
            repeatCount = ValueAnimator.INFINITE
            start()
        }
    }

    override fun requestDisallowInterceptTouchEvent(disallowIntercept: Boolean) {
        if (brandControls == null || !disallowIntercept) super.requestDisallowInterceptTouchEvent(disallowIntercept)
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        if (event.pointerCount != 1 || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            cancelInteractions()
            return false
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                ++dispatchGeneration
                // Horizontal swipes step input modes; empty header space can also dismiss downward.
                gesture?.begin(event.x, event.y, horizontal = true, down = true)
            }
            MotionEvent.ACTION_MOVE -> {
                val axis = gesture?.move(event.x, event.y) ?: ImeGestureSession.Axis.NONE
                if (axis != ImeGestureSession.Axis.NONE) parent?.requestDisallowInterceptTouchEvent(true)
            }
        }
        return (gesture?.axis ?: ImeGestureSession.Axis.NONE) != ImeGestureSession.Axis.NONE
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.pointerCount != 1 || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            cancelInteractions()
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> gesture?.move(event.x, event.y)
            MotionEvent.ACTION_UP -> {
                val direction = gesture?.release(event.x, event.y, maxOf(width / 3f, touchSlop), dp(100).toFloat())
                val generation = dispatchGeneration
                post {
                    if (generation == dispatchGeneration && isAttachedToWindow && isShown) {
                        when (direction) {
                            ImeGestureSession.Direction.LEFT -> onModeStep(1)
                            ImeGestureSession.Direction.RIGHT -> onModeStep(-1)
                            ImeGestureSession.Direction.DOWN -> onHide()
                            else -> Unit
                        }
                    }
                }
            }
        }
        return true
    }

    fun cancelInteractions() {
        ++dispatchGeneration
        toolsPopup?.dismiss()
        brandControls?.cancelInteractions()
        modes?.cancelInteractions()
        gesture?.cancel()
        pulse?.cancel()
        pulse = null
        indicatorView?.alpha = 1f
        fun cancel(view: View) {
            view.isPressed = false
            view.cancelPendingInputEvents()
            view.cancelLongPress()
            if (view is ViewGroup) for (index in 0 until view.childCount) cancel(view.getChildAt(index))
        }
        cancel(this)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        ensurePulse()
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        if (visibility != VISIBLE) { cancelInteractions() }
        else if (isAttachedToWindow) ensurePulse()
    }

    override fun onDetachedFromWindow() {
        cancelInteractions()
        pulse?.cancel()
        pulse = null
        super.onDetachedFromWindow()
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private companion object {
        const val DROPDOWN_WIDTH_DP = 224
    }
}

// Keep live and editor slots aligned, capping the 90-unit boxes at 36dp.
internal fun View.toolbarScale(widthSpec: Int) =
    minOf(View.MeasureSpec.getSize(widthSpec) / 1080f, resources.displayMetrics.density * 36f / 90f)
