package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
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
    }
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).toInt()
    private val originalHeight = prefs.getInt(HEIGHT_KEY, OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP)
    private val originalRaise = prefs.getInt(RAISE_KEY, OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP)
    private val hadHeight = prefs.contains(HEIGHT_KEY)
    private val hadRaise = prefs.contains(RAISE_KEY)
    private val originalInset = prefs.getInt(SIDE_INSET_KEY, 0)
    private val hadInset = prefs.contains(SIDE_INSET_KEY)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.WHITE
        strokeWidth = dp(2).coerceAtLeast(1).toFloat()
        style = Paint.Style.STROKE
    }
    private val status = TextView(context).apply {
        gravity = Gravity.CENTER; setTextColor(Color.WHITE); textSize = 12f
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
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
    private var previewPanel: View? = null
    private fun resetTransform() {
        previewPanel?.apply { translationY = 0f; scaleY = 1f }
        previewPanel = null
    }
    override fun onDetachedFromWindow() { resetTransform(); super.onDetachedFromWindow() }
    private fun syncFrame() {
        if (width <= 0 || height <= 0) return
        val inset = (prefs.getInt(SIDE_INSET_KEY, 0).coerceIn(0, MAX_SIDE_INSET_DP) * density).toInt()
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
        val margin = dp(EDGE_MARGIN_DP)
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
        // Keep the full-width touch shield, but dim only the live keyboard frame.
        background = object : android.graphics.drawable.ColorDrawable(0x99000000.toInt()) {
            override fun draw(canvas: Canvas) {
                val save = canvas.save()
                canvas.clipRect(frame)
                super.draw(canvas)
                canvas.restoreToCount(save)
            }
        }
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
                    fun applyInset(deltaDp: Float) {
                        val next = (startInset + deltaDp).toInt().coerceIn(0, MAX_SIDE_INSET_DP)
                        if (prefs.getInt(SIDE_INSET_KEY, 0) == next) return
                        prefs.edit().putInt(SIDE_INSET_KEY, next).apply()
                        preview()
                    }
                    when (event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            downX = event.rawX
                            startInset = prefs.getInt(SIDE_INSET_KEY, 0).coerceIn(0, MAX_SIDE_INSET_DP)
                            parent?.requestDisallowInterceptTouchEvent(true)
                        }
                        MotionEvent.ACTION_MOVE -> applyInset((event.rawX - downX) / density * if (left) 1 else -1)
                        MotionEvent.ACTION_UP -> {
                            applyInset((event.rawX - downX) / density * if (left) 1 else -1)
                            parent?.requestDisallowInterceptTouchEvent(false)
                        }
                        MotionEvent.ACTION_CANCEL -> {
                            if (prefs.getInt(SIDE_INSET_KEY, 0) != startInset) {
                                prefs.edit().putInt(SIDE_INSET_KEY, startInset).apply()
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
        val actions = LinearLayout(context).apply { gravity = Gravity.CENTER }
        actionBar = actions
        fun action(symbol: String, title: String, id: String, run: () -> Unit) {
            actions.addView(TextView(context).apply {
                text = "$symbol\n$title"; textSize = 22f; gravity = Gravity.CENTER
                setTextColor(Color.WHITE); contentDescription = title; tag = id
                isFocusable = true; setOnClickListener { run() }
            }, LinearLayout.LayoutParams(0, dp(ACTION_HEIGHT_DP), 1f))
        }
        action("↶", "重置", "ime-position-reset") {
            prefs.edit().remove(HEIGHT_KEY).remove(RAISE_KEY).remove(SIDE_INSET_KEY).apply()
            preview()
        }
        action("×", "取消", "ime-position-cancel") {
            prefs.edit().apply {
                if (hadHeight) putInt(HEIGHT_KEY, originalHeight) else remove(HEIGHT_KEY)
                if (hadRaise) putInt(RAISE_KEY, originalRaise) else remove(RAISE_KEY)
                if (hadInset) putInt(SIDE_INSET_KEY, originalInset) else remove(SIDE_INSET_KEY)
            }.apply()
            syncFrame(); onPreview(); onClose()
        }
        action("✓", "确定", "ime-position-confirm") { onClose() }
        addView(actions, LayoutParams(-1, dp(ACTION_HEIGHT_DP), Gravity.CENTER).apply {
            leftMargin = dp(EDGE_MARGIN_DP); rightMargin = dp(EDGE_MARGIN_DP)
        })
        updateStatus()
    }
    private fun updateStatus() {
        status.text = "高度 ${OpenLessImeService.panelHeightDp(context)} · 底部抬高 ${OpenLessImeService.raiseHeightDp(context)}\n左右内收 ${prefs.getInt(SIDE_INSET_KEY, 0)} · 拖动两侧收窄按键"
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
        setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    previewPanel = this@ImeDockedPositionEditor.parent as? View
                    var ancestor = previewPanel
                    while (ancestor?.parent is View && ancestor.parent !is ImeFlexShell) ancestor = ancestor.parent as View
                    if (ancestor?.parent is ImeFlexShell) previewPanel = ancestor
                    downY = event.rawY
                    startHeight = OpenLessImeService.panelHeightDp(context)
                    startRaise = OpenLessImeService.raiseHeightDp(context)
                    previewPanel?.pivotY = (previewPanel?.height ?: 0) - dp(startRaise).toFloat()
                    parent?.requestDisallowInterceptTouchEvent(true)
                }
                MotionEvent.ACTION_MOVE -> {
                    val panel = previewPanel ?: return@setOnTouchListener true
                    val delta = (downY - event.rawY) / density
                    val size = (startHeight + delta).coerceIn(
                        OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP.toFloat(),
                        OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP.toFloat(),
                    )
                    val raise = (startRaise + delta).coerceIn(
                        OpenLessImeService.MIN_KEYBOARD_RAISE_DP.toFloat(),
                        OpenLessImeService.MAX_KEYBOARD_RAISE_DP.toFloat(),
                    )
                    if (height) panel.scaleY = size / startHeight.coerceAtLeast(1) else panel.translationY = (startRaise - raise) * density
                }
                MotionEvent.ACTION_UP -> {
                    val panel = previewPanel
                    if (panel == null) return@setOnTouchListener true
                    val delta = (downY - event.rawY) / density
                    val size = (startHeight + delta).coerceIn(
                        OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP.toFloat(),
                        OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP.toFloat(),
                    )
                    val raise = (startRaise + delta).coerceIn(
                        OpenLessImeService.MIN_KEYBOARD_RAISE_DP.toFloat(),
                        OpenLessImeService.MAX_KEYBOARD_RAISE_DP.toFloat(),
                    )
                    val key = if (height) HEIGHT_KEY else RAISE_KEY
                    val value = if (height) size.toInt() else raise.toInt()
                    val fallback = if (height) OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP else OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP
                    val changed = prefs.getInt(key, fallback) != value
                    if (changed) prefs.edit().putInt(key, value).apply()
                    // Clear the preview transform only together with the committed
                    // preference; the shell re-lays out inside its fixed footprint,
                    // so the committed frame matches the preview with no bounce.
                    panel.apply { translationY = 0f; scaleY = 1f }
                    previewPanel = null
                    parent?.requestDisallowInterceptTouchEvent(false)
                    if (changed) preview() else { updateStatus(); invalidate() }
                }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> {
                    resetTransform()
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
