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
    private val onVoice: () -> Unit = {},
) : LinearLayout(context) {
    val indicator: View
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val gesture = ImeGestureSession(touchSlop)
    private var dispatchGeneration = 0L
    private var pulse: ObjectAnimator? = null
    private var ready = true

    var onTools: (() -> Unit)? = null
    var onAi: (() -> Unit)? = null
    var onTranslation: (() -> Unit)? = null
    // Use a dedicated square brand asset, never an OEM-masked launcher icon or
    // the nearly white, horizontal wordmark passed by legacy callers.
    private val brandIcon = requireNotNull(context.getDrawable(R.drawable.ime_openless_logo)).mutate()
    private var toolsPopup: android.widget.PopupWindow? = null
    private var expanded = false
    private var logo: TextView? = null
    private val shortcuts = ImeToolbarSlots(context)
    private val hideButton by lazy {
        roundButton("⌄", "关闭键盘") { onHide() }.apply { tag = "ime-toolbar-hide" }
    }
    var onToolbarAction: ((String) -> Unit)? = null
    private var clipboardCapsule: TextView? = null
    fun setClipboardCapsule(text: String?, paste: () -> Unit) {
        val hadCapsule = clipboardCapsule != null
        clipboardCapsule?.let { removeView(it) }
        clipboardCapsule = null
        if (!text.isNullOrBlank()) shortcuts.visibility = GONE
        else if (hadCapsule) shortcuts.visibility = VISIBLE
        if (!text.isNullOrBlank()) {
            clipboardCapsule = TextView(context).apply {
                tag = "ime-toolbar-clipboard-capsule"
                this.text = text.replace('\n', ' ')
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
                gravity = Gravity.CENTER_VERTICAL
                setPadding(dp(12), 0, dp(12), 0)
                textSize = 14f
                setTextColor(palette.text)
                background = GradientDrawable().apply { cornerRadius = dp(16).toFloat(); setColor(palette.key) }
                setOnClickListener { paste() }
            }
            addView(clipboardCapsule, indexOfChild(hideButton), LayoutParams(0, dp(32), 1f).apply { setMargins(dp(8), 0, dp(8), 0) })
            logo?.visibility = VISIBLE
            hideButton.visibility = VISIBLE
        }
    }
    fun setCandidatesActive(value:Boolean) {
        if (clipboardCapsule != null) return
        logo?.visibility=if(value)GONE else VISIBLE
        shortcuts.visibility=if(value)INVISIBLE else VISIBLE
        hideButton.visibility=if(value)GONE else VISIBLE
    }
    fun setPanelExpanded(value: Boolean) {
        expanded = value
        logo?.contentDescription = if (value) "收起面板" else "OpenLess 工具"
        logo?.invalidate()
    }
    fun refreshToolbar() {
        cancelVoiceHold?.invoke()
        shortcuts.removeAllViews()
        val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        val visible = ImeToolbarConfig.visible(prefs)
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
            shortcuts.addView(roundButton(when(id) { "voice" -> "♩ 语音输入"; "kaomoji" -> "☺"; "translation" -> "文ᴬ"; "polish" -> "✧"; "settings" -> "⚙"; "numbers" -> "123"; "language" -> "中英"; "clipboard" -> "▣"; "modes" -> "⌨"; "system" -> "◎"; "symbols" -> "#"; "floating" -> "▱"; "onehand" -> "◧"; "handwriting" -> "✎"; else -> "⋯" }, ImeToolbarConfig.labels.getValue(id)) {
                onToolbarAction?.invoke(id) ?: when(id) { "voice" -> onVoice(); "translation" -> onTranslation?.invoke(); "polish" -> onAi?.invoke(); else -> Unit }
            }.apply { tag = "ime-toolbar-$id" }, LayoutParams(dp(if (id == "voice") 85 else 30), dp(30)).apply {marginStart=dp(6)})
        }
        requestLayout()
    }
    private var cancelVoiceHold: (() -> Unit)? = null
    fun bindVoiceHold(start: () -> Boolean, end: (Boolean) -> Unit) =
        bindVoiceSlide({ _, _ -> start() }, end)
    fun bindVoiceSlide(start: (Float, Float) -> Boolean, end: (Boolean) -> Unit, move: (Float, Float) -> Unit = { _, _ -> }) {
        cancelVoiceHold?.invoke()
        val voice = shortcuts.findViewWithTag<View>("ime-toolbar-voice") ?: return
        val handler = android.os.Handler(android.os.Looper.getMainLooper())
        var held = false; var started = false; var y = 0f; var x = 0f
        var pointer = MotionEvent.INVALID_POINTER_ID
        val hold = Runnable { if(pointer != MotionEvent.INVALID_POINTER_ID && voice.isAttachedToWindow && voice.isShown) { held = true; started = start(x, y) } }
        fun cancel() {
            handler.removeCallbacks(hold)
            pointer = MotionEvent.INVALID_POINTER_ID
            held = true
            val wasStarted = started; started = false
            voice.parent?.requestDisallowInterceptTouchEvent(false)
            if(wasStarted) end(true)
        }
        cancelVoiceHold = ::cancel
        voice.setOnTouchListener { view, event ->
            when(event.actionMasked) {
                MotionEvent.ACTION_DOWN -> { cancel(); pointer=event.getPointerId(0); held=false; started=false; y=event.rawY; x=event.rawX; view.parent?.requestDisallowInterceptTouchEvent(true); handler.postDelayed(hold, ViewConfiguration.getLongPressTimeout().toLong()) }
                MotionEvent.ACTION_UP -> { handler.removeCallbacks(hold); val valid=pointer==event.getPointerId(0) && event.pointerCount==1; pointer=MotionEvent.INVALID_POINTER_ID; val wasStarted=started; started=false; if(wasStarted) { move(event.rawX, event.rawY); end(!valid) } else if(valid && !held)view.performClick(); view.parent?.requestDisallowInterceptTouchEvent(false) }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_CANCEL -> cancel()
                MotionEvent.ACTION_MOVE -> if(event.pointerCount!=1 || event.findPointerIndex(pointer)<0)cancel() else if(started)move(event.rawX, event.rawY)
            }
            true
        }
    }

    private fun roundButton(symbol: String, description: String, action: () -> Unit) = object : TextView(context) {
        private val iconPaint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
        override fun onDraw(canvas: android.graphics.Canvas) {
            iconPaint.color = currentTextColor
            when {
                symbol.startsWith("♩") -> {
                    val scale = width / 256f
                    ImeIcons.microphone(canvas, iconPaint, 42f * scale, height / 2f, 45f * scale)
                    iconPaint.typeface = Typeface.create("sans-serif", Typeface.BOLD)
                    iconPaint.textSize = textSize
                    canvas.drawText("语音输入", 77f * scale, height/2f-(iconPaint.fontMetrics.ascent+iconPaint.fontMetrics.descent)/2f, iconPaint)
                }
                symbol == "⌄" -> ImeIcons.chevron(canvas, iconPaint, width/2f, height/2f, width*.52f)
                symbol == "⌘" -> {
                    if (expanded) ImeIcons.chevron(canvas, iconPaint, width/2f, height/2f, width*.52f)
                    else {
                        val bounds = android.graphics.RectF(0f, 0f, width.toFloat(), height.toFloat())
                        val radius = minOf(width, height) * .22f
                        val save = canvas.save()
                        canvas.clipPath(android.graphics.Path().apply { addRoundRect(bounds, radius, radius, android.graphics.Path.Direction.CW) })
                        brandIcon.setBounds(0, 0, width, height)
                        brandIcon.draw(canvas)
                        canvas.restoreToCount(save)
                    }
                }
                else -> super.onDraw(canvas)
            }
        }
    }.apply {
        text = symbol
        textSize = 23f
        gravity = Gravity.CENTER
        includeFontPadding = false
        setTextColor(palette.text)
        background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(palette.key) }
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
        // Modes remain available on demand, never as a permanent second header row.
        val menu = LinearLayout(context).apply {
            orientation = VERTICAL
            setPadding(dp(12), dp(12), dp(12), dp(12))
            background = GradientDrawable().apply { cornerRadius = dp(16).toFloat(); setColor(palette.surface) }
            addView(modeBar, LayoutParams(LayoutParams.MATCH_PARENT, dp(48)))
            addView(TextView(context).apply {
                text = "输入法设置"; textSize = 16f; gravity = Gravity.CENTER; setTextColor(palette.text)
                setOnClickListener { toolsPopup?.dismiss(); onKeyboardSettings() }
                setOnLongClickListener { toolsPopup?.dismiss(); onSettings(); true }
            }, LayoutParams(LayoutParams.MATCH_PARENT, dp(48)))
        }
        val menuButton = roundButton("⌘", "键盘工具 / Keyboard tools") {
            if (onTools != null) onTools?.invoke() else showModeMenu()
        }.apply {
            tag = "ime-toolbar-more"; setTextColor(palette.accent)
            background = GradientDrawable().apply { cornerRadius=dp(7).toFloat(); setColor(palette.key) }
        }
        toolsPopup = android.widget.PopupWindow(menu, dp(310), LayoutParams.WRAP_CONTENT, true).apply {
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT))
            elevation = dp(8).toFloat()
            isOutsideTouchable = true
        }
        logo = menuButton
        addView(menuButton, LayoutParams(dp(30), dp(30)))
        indicator = View(context).apply {
            visibility = GONE
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            background = GradientDrawable().apply { shape = GradientDrawable.OVAL }
        }
        addView(indicator, LayoutParams(0, 0))
        shortcuts.tag = "ime-toolbar-fixed-slots"
        addView(shortcuts, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply { marginStart = dp(12) })
        addView(hideButton, LayoutParams(dp(30), dp(30)))
        refreshToolbar()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val scale = View.MeasureSpec.getSize(widthMeasureSpec) / 1080f
        setPadding((68 * scale).toInt(), 0, (68 * scale).toInt(), 0)
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            val params = child.layoutParams as LayoutParams
            if (child is TextView) {
                params.width = ((if (child.tag == "ime-toolbar-voice") 256 else 90) * scale).toInt()
                params.height = (90 * scale).toInt()
                params.marginStart = (if (child === hideButton) 22 * scale else 0f).toInt()
                params.leftMargin = params.marginStart
                child.setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, (if (child.tag == "ime-toolbar-voice") 37f else 48f) * scale)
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
        if (isAttachedToWindow) toolsPopup?.showAsDropDown(this)
    }

    fun renderLink(color: Int, healthy: Boolean) {
        ready = healthy
        (indicator.background as GradientDrawable).apply {
            setColor(color)
            setStroke(if (Color.luminance(color) > 0.75 && Color.luminance(palette.surface) > 0.5) dp(1) else 0, palette.separator)
        }
        pulse?.duration = if (ready) 1800L else 900L
        ensurePulse()
    }

    private fun ensurePulse() {
        if (indicator.visibility != VISIBLE || !isAttachedToWindow || !isShown || !ValueAnimator.areAnimatorsEnabled()) {
            pulse?.cancel()
            pulse = null
            indicator.alpha = 1f
            return
        }
        if (pulse?.isRunning == true) return
        pulse = ObjectAnimator.ofFloat(indicator, View.ALPHA, 1f, 0.4f).apply {
            duration = if (ready) 1800L else 900L
            repeatMode = ValueAnimator.REVERSE
            repeatCount = ValueAnimator.INFINITE
            start()
        }
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        if (event.pointerCount != 1 || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            cancelInteractions()
            return false
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                ++dispatchGeneration
                // Buttons own horizontal gestures; only empty header space can dismiss downward.
                gesture.begin(event.x, event.y, horizontal = false, down = true)
            }
            MotionEvent.ACTION_MOVE -> if (gesture.move(event.x, event.y) != ImeGestureSession.Axis.NONE) {
                parent?.requestDisallowInterceptTouchEvent(true)
            }
        }
        return gesture.axis != ImeGestureSession.Axis.NONE
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.pointerCount != 1 || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            cancelInteractions()
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> gesture.move(event.x, event.y)
            MotionEvent.ACTION_UP -> {
                val direction = gesture.release(event.x, event.y, maxOf(width / 3f, touchSlop), dp(100).toFloat())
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
        cancelVoiceHold?.invoke()
        ++dispatchGeneration
        toolsPopup?.dismiss()
        gesture.cancel()
        pulse?.cancel()
        pulse = null
        indicator.alpha = 1f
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
}
