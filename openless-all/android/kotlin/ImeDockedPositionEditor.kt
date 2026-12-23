package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/** A live, non-typing overlay on the docked keys, like the reference adjustment sheet.
 * Raw screen coordinates keep a drag stable while the IME itself moves/resizes. */
internal class ImeDockedPositionEditor(
    context: Context,
    private val prefs: SharedPreferences,
    private val onPreview: () -> Unit,
    private val onClose: () -> Unit,
    palette: ImePalette? = null,
) : FrameLayout(context) {
    private companion object {
        const val SIDE_INSET_KEY = "keyboard_side_inset_dp"
        const val HEIGHT_KEY = OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP
        const val RAISE_KEY = OpenLessImeService.PREF_KEYBOARD_RAISE_DP
        const val MAX_SIDE_INSET_DP = 64
        const val SIDE_HANDLE_DP = 32
        const val ACTION_HEIGHT_DP = 88
        const val STATUS_TOP_DP = 30
        const val STATUS_HEIGHT_DP = 32
        const val EDGE_MARGIN_DP = 24
        const val ACTION_MIN_TOUCH_DP = 48
        /** ETS resize overlay leaves >=180vp of operable width; mirror it so a
         *  narrow phone can never inset the key area shut. */
        const val MIN_OPERABLE_WIDTH_DP = 180
    }
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).toInt()
    var panelDp = OpenLessImeService.panelHeightDp(context)
        private set
    var raiseDp = OpenLessImeService.raiseHeightDp(context)
        private set
    var insetDp = prefs.getInt(SIDE_INSET_KEY, 0).coerceIn(0, MAX_SIDE_INSET_DP).coerceAtMost(maxInsetDp())
        private set
    private var reset = false
    // ETS resize overlay: accent frame + accent-tinted scrim. Palette is
    // optional so legacy callers keep the white-on-black look; IME callers
    // pass their palette for correct dark/light rendering.
    private val frameColor: Int = palette?.accent ?: Color.WHITE
    private val scrimColor: Int = palette?.accent?.let { (it and 0x00ffffff) or (0x14000000) } ?: 0x99000000.toInt()
    private val actionTextColor: Int = palette?.text ?: Color.WHITE
    private val actionPanelColor: Int = palette?.surface ?: 0xFF222222.toInt()
    private val actionKeyColor: Int = palette?.key ?: 0xFF3A3A3A.toInt()
    private val confirmFillColor: Int = palette?.accent?.let { (it and 0x00ffffff) or (0x33000000) } ?: 0xFF3A3A3A.toInt()
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = frameColor
        strokeWidth = dp(2).coerceAtLeast(1).toFloat()
        style = Paint.Style.STROKE
    }
    private val activePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = frameColor
        strokeWidth = dp(3).coerceAtLeast(2).toFloat()
        style = Paint.Style.STROKE
    }
    private val status = TextView(context).apply {
        gravity = Gravity.CENTER; setTextColor(actionTextColor); textSize = 12f
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private var activeEdge: String? = null
    private fun maxInsetDp(): Int {
        val screenDp = resources.displayMetrics.widthPixels / density.toInt().coerceAtLeast(1)
        val byOperable = ((screenDp - MIN_OPERABLE_WIDTH_DP) / 2).coerceAtLeast(0)
        return minOf(MAX_SIDE_INSET_DP, byOperable)
    }
    /** Current on-screen keyboard display rectangle in editor coordinates.
     * The side inset shrinks the actual character area symmetrically, so the
     * frame, handles, overlay icons and status all follow the same rectangle. */
    private val frame = Rect()
    private var topHandle: View? = null
    private var bottomHandle: View? = null
    private var leftHandle: View? = null
    private var rightHandle: View? = null
    private var actionBar: View? = null
    private var downY = 0f
    private var startHeight = OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP
    private var startRaise = OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP
    private fun syncFrame() {
        if (width <= 0 || height <= 0) return
        val inset = (insetDp * density).toInt()
            .coerceAtMost(width / 2)
        frame.set(inset, 0, width - inset, height)
        val f = frame
        val sideWidth = dp(SIDE_HANDLE_DP).coerceAtMost(width)
        val edgeHeight = dp(SIDE_HANDLE_DP).coerceAtMost(height)
        place(topHandle, f.left, 0, f.right, edgeHeight)
        place(bottomHandle, f.left, height - edgeHeight, f.right, height)
        place(leftHandle, f.left, 0, f.left + sideWidth, height)
        place(rightHandle, f.right - sideWidth, 0, f.right, height)
        val statusTop = dp(STATUS_TOP_DP).coerceAtMost((height - dp(STATUS_HEIGHT_DP)).coerceAtLeast(0))
        place(status, f.left + dp(4), statusTop, f.right - dp(4), statusTop + dp(STATUS_HEIGHT_DP))
        val margin = dp(if (width < dp(360)) 8 else EDGE_MARGIN_DP)
        val actionLeft = (f.left + margin).coerceAtMost(f.right)
        val actionRight = (f.right - margin).coerceAtLeast(actionLeft)
        val actionHeight = dp(ACTION_HEIGHT_DP).coerceAtMost(height)
        val actionTop = ((height - actionHeight) / 2).coerceAtLeast(0)
        place(actionBar, actionLeft, actionTop, actionRight, actionTop + actionHeight)
    }
    private fun place(view: View?, l: Int, t: Int, r: Int, b: Int) {
        val v = view ?: return
        val w = (r - l).coerceAtLeast(0)
        val h = (b - t).coerceAtLeast(0)
        if (v.measuredWidth != w || v.measuredHeight != h) {
            v.measure(
                MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY),
            )
        }
        v.layout(l, t, l + v.measuredWidth, t + v.measuredHeight)
    }
    init {
        tag = "ime-position-editor"
        setWillNotDraw(false)
        setBackgroundColor(scrimColor)
        isClickable = true
        val top = handle("ime-position-height", "上下拖动调整键盘高度", true)
        topHandle = top
        addView(top, LayoutParams(LayoutParams.MATCH_PARENT, dp(32), Gravity.TOP))
        val bottom = handle("ime-position-raise", "上下拖动调整底部抬高", false)
        bottomHandle = bottom
        addView(bottom, LayoutParams(LayoutParams.MATCH_PARENT, dp(32), Gravity.BOTTOM))
        for (left in listOf(true, false)) {
            var downX = 0f
            var startInset = 0
            val side = View(context).apply {
                tag = if (left) "ime-position-left" else "ime-position-right"
                contentDescription = "左右拖动对称收窄按键区域"
                setOnTouchListener { _, event ->
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> { activeEdge = if (left) "left" else "right"; invalidate() }
                        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { activeEdge = null; invalidate() }
                    }
                    fun applyInset(deltaDp: Float) {
                        val next = (startInset + deltaDp).toInt().coerceIn(0, MAX_SIDE_INSET_DP).coerceAtMost(maxInsetDp())
                        if (insetDp == next) return
                        insetDp = next
                        preview()
                    }
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            downX = event.rawX
                            startInset = insetDp
                            parent?.requestDisallowInterceptTouchEvent(true)
                        }
                        MotionEvent.ACTION_MOVE -> applyInset((event.rawX - downX) / density * if (left) 1 else -1)
                        MotionEvent.ACTION_UP -> {
                            applyInset((event.rawX - downX) / density * if (left) 1 else -1)
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                        MotionEvent.ACTION_CANCEL -> {
                            if (insetDp != startInset) {
                                insetDp = startInset
                                preview()
                            }
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                    }
                    true
                }
            }
            if (left) leftHandle = side else rightHandle = side
            addView(side, LayoutParams(dp(SIDE_HANDLE_DP), LayoutParams.MATCH_PARENT, if (left) Gravity.LEFT else Gravity.RIGHT))
        }
        addView(status, LayoutParams(-1, dp(STATUS_HEIGHT_DP), Gravity.TOP).apply { topMargin = dp(STATUS_TOP_DP) })
        val actions = LinearLayout(context).apply {
            gravity = Gravity.CENTER
            orientation = LinearLayout.HORIZONTAL
            background = GradientDrawable().apply {
                cornerRadius = dp(16).toFloat()
                setColor(actionPanelColor)
                setStroke(dp(1), palette?.separator ?: 0xFF555555.toInt())
            }
            val padH = dp(8)
            setPadding(padH, 0, padH, 0)
        }
        actionBar = actions
        fun action(symbol: String, title: String, id: String, primary: Boolean = false, run: () -> Unit) {
            actions.addView(TextView(context).apply {
                text = "$symbol\n$title"; textSize = 22f; gravity = Gravity.CENTER
                includeFontPadding = false
                minimumWidth = dp(ACTION_MIN_TOUCH_DP); minimumHeight = dp(ACTION_MIN_TOUCH_DP)
                setTextColor(if (primary) (palette?.accent ?: Color.WHITE) else actionTextColor)
                contentDescription = title; tag = id
                isFocusable = true
                background = GradientDrawable().apply {
                    cornerRadius = dp(14).toFloat()
                    setColor(if (primary) confirmFillColor else actionKeyColor)
                    if (primary) setStroke(dp(1), palette?.accent ?: Color.WHITE)
                }
                setOnClickListener { run() }
            }, LinearLayout.LayoutParams(0, dp(ACTION_HEIGHT_DP), 1f).apply {
                val m = dp(4); marginStart = m; marginEnd = m
            })
        }
        action("×", "取消", "ime-position-cancel") {
            panelDp = OpenLessImeService.panelHeightDp(context)
            raiseDp = OpenLessImeService.raiseHeightDp(context)
            insetDp = prefs.getInt(SIDE_INSET_KEY, 0).coerceIn(0, MAX_SIDE_INSET_DP).coerceAtMost(maxInsetDp())
            reset = false
            syncFrame()
            onClose()
        }
        action("↶", "重置", "ime-position-reset") {
            panelDp = OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP
            raiseDp = OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP
            insetDp = 0
            reset = true
            preview()
        }
        // Move = same vertical raise drag as the bottom handle, exposed as a
        // labelled button for narrow screens where the 32dp edge strip is hard
        // to grab. Dragging it previews raiseDp; cancel restores it.
        // Centre move affordance: deep translucent fill (no grey key fill) with
        // a white label so the glyph stays legible over any panel colour.
        run {
            var moveDownY = 0f; var moveStartRaise = raiseDp
            actions.addView(TextView(context).apply {
                text = "↕\n移动"; textSize = 22f; gravity = Gravity.CENTER
                includeFontPadding = false
                minimumWidth = dp(ACTION_MIN_TOUCH_DP); minimumHeight = dp(ACTION_MIN_TOUCH_DP)
                setTextColor(Color.WHITE); contentDescription = "上下拖动移动键盘"
                tag = "ime-position-move"; isFocusable = true
                background = GradientDrawable().apply {
                    cornerRadius = dp(14).toFloat(); setColor(0xB3000000.toInt())
                }
                setOnTouchListener { _, event ->
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            moveDownY = event.rawY; moveStartRaise = raiseDp
                            activeEdge = "bottom"; invalidate()
                            parent?.requestDisallowInterceptTouchEvent(true)
                        }
                        MotionEvent.ACTION_MOVE -> {
                            val next = (moveStartRaise + ((moveDownY - event.rawY) / density).toInt()).coerceIn(
                                OpenLessImeService.MIN_KEYBOARD_RAISE_DP, OpenLessImeService.MAX_KEYBOARD_RAISE_DP)
                            if (next != raiseDp) { raiseDp = next; preview() }
                        }
                        MotionEvent.ACTION_UP -> {
                            activeEdge = null; invalidate()
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                        MotionEvent.ACTION_CANCEL -> {
                            if (raiseDp != moveStartRaise) { raiseDp = moveStartRaise; preview() }
                            activeEdge = null; invalidate()
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                    }
                    true
                }
            }, LinearLayout.LayoutParams(0, dp(ACTION_HEIGHT_DP), 1f).apply {
                val m = dp(4); marginStart = m; marginEnd = m
            })
        }
        action("✓", "确定", "ime-position-confirm", primary = true) {
            prefs.edit().apply {
                if (reset && panelDp == OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP) remove(HEIGHT_KEY) else putInt(HEIGHT_KEY, panelDp)
                if (reset && raiseDp == OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP) remove(RAISE_KEY) else putInt(RAISE_KEY, raiseDp)
                if (reset && insetDp == 0) remove(SIDE_INSET_KEY) else putInt(SIDE_INSET_KEY, insetDp)
            }.apply()
            onClose()
        }
        addView(actions, LayoutParams(-1, dp(ACTION_HEIGHT_DP), Gravity.CENTER).apply {
            leftMargin = dp(EDGE_MARGIN_DP); rightMargin = dp(EDGE_MARGIN_DP)
        })
        updateStatus()
    }
    private fun updateStatus() {
        status.text = "高度 $panelDp · 底部抬高 $raiseDp\n左右内收 $insetDp · 拖动两侧收窄按键"
    }
    private fun preview() {
        updateStatus()
        syncFrame()
        onPreview()
        invalidate()
    }
    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        syncFrame()
    }
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        syncFrame()
    }
    private fun handle(id: String, description: String, height: Boolean) = View(context).apply {
        tag = id; contentDescription = description
        minimumHeight = dp(48); minimumWidth = dp(48)
        setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> { activeEdge = if (height) "top" else "bottom"; invalidate() }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { activeEdge = null; invalidate() }
            }
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downY = event.rawY
                    startHeight = panelDp
                    startRaise = raiseDp
                    parent?.requestDisallowInterceptTouchEvent(true)
                }
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                    val delta = ((downY - event.rawY) / density).toInt()
                    val nextHeight = if (height) (startHeight + delta).coerceIn(
                        OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP, OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP) else panelDp
                    val nextRaise = if (!height) (startRaise + delta).coerceIn(
                        OpenLessImeService.MIN_KEYBOARD_RAISE_DP, OpenLessImeService.MAX_KEYBOARD_RAISE_DP) else raiseDp
                    if (nextHeight != panelDp || nextRaise != raiseDp) {
                        panelDp = nextHeight
                        raiseDp = nextRaise
                        preview()
                    }
                    if (event.actionMasked == MotionEvent.ACTION_UP) parent?.requestDisallowInterceptTouchEvent(false)
                }
                MotionEvent.ACTION_CANCEL -> {
                    panelDp = startHeight
                    raiseDp = startRaise
                    preview()
                    parent?.requestDisallowInterceptTouchEvent(false)
                }
            }
            true
        }
    }
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        if (width <= 0 || height <= 0) return
        if (frame.isEmpty) syncFrame()
        val f = frame
        if (f.right <= f.left || f.bottom <= f.top) return
        val half = paint.strokeWidth / 2f
        // Outer frame flush with the actual display boundary; no outer padding.
        canvas.drawRect(f.left + half, f.top + half, f.right - half, f.bottom - half, paint)
        // Active edge (being dragged) draws thicker so the touch point reads.
        val ah = activePaint.strokeWidth / 2f
        when (activeEdge) {
            "top" -> canvas.drawLine(f.left + ah, f.top + ah, f.right - ah, f.top + ah, activePaint)
            "bottom" -> canvas.drawLine(f.left + ah, f.bottom - ah, f.right - ah, f.bottom - ah, activePaint)
            "left" -> canvas.drawLine(f.left + ah, f.top + ah, f.left + ah, f.bottom - ah, activePaint)
            "right" -> canvas.drawLine(f.right - ah, f.top + ah, f.right - ah, f.bottom - ah, activePaint)
        }
        // Visible grip pills at edge midpoints (ETS 18x4 / 4x12 bars), sized to
        // the actual touch strips so narrow screens still show a grab target.
        val gripPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = frameColor; style = Paint.Style.FILL }
        fun grip(cx: Float, cy: Float, wDp: Int, hDp: Int) {
            val w = dp(wDp).toFloat(); val h = dp(hDp).toFloat()
            canvas.drawRoundRect(RectF(cx - w / 2f, cy - h / 2f, cx + w / 2f, cy + h / 2f), h / 2f, h / 2f, gripPaint)
        }
        grip((f.left + f.right) / 2f, f.top + dp(16).toFloat(), 36, 6)
        grip((f.left + f.right) / 2f, f.bottom - dp(16).toFloat(), 36, 6)
        grip(f.left + dp(16).toFloat(), (f.top + f.bottom) / 2f, 6, 24)
        grip(f.right - dp(16).toFloat(), (f.top + f.bottom) / 2f, 6, 24)
        val midX = (f.left + f.right) / 2f
        val midY = (f.top + f.bottom) / 2f
        val arm = dp(14).toFloat()
        for (i in 0..2) {
            val off = half + dp(i * 3)
            canvas.drawLine(midX - arm, f.top + off, midX + arm, f.top + off, paint)
            canvas.drawLine(midX - arm, f.bottom - off, midX + arm, f.bottom - off, paint)
            canvas.drawLine(f.left + off, midY - arm, f.left + off, midY + arm, paint)
            canvas.drawLine(f.right - off, midY - arm, f.right - off, midY + arm, paint)
        }
    }
}
