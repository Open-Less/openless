package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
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
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).toInt()
    private val originalHeight = prefs.getInt("keyboard_height_dp", 300)
    private val originalRaise = prefs.getInt("keyboard_raise_dp", 0)
    private val hadHeight = prefs.contains("keyboard_height_dp")
    private val hadRaise = prefs.contains("keyboard_raise_dp")
    private val originalInset = prefs.getInt("keyboard_side_inset_dp", 0)
    private val hadInset = prefs.contains("keyboard_side_inset_dp")
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE; strokeWidth = dp(2).toFloat() }
    private val status = TextView(context).apply {
        gravity = Gravity.CENTER; setTextColor(Color.WHITE); textSize = 12f
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private var downY = 0f
    private var startHeight = 300
    private var startRaise = 0
    private var previewPanel: View? = null
    private fun resetTransform() {
        previewPanel?.apply { translationY = 0f; scaleY = 1f }
        previewPanel = null
    }
    override fun onDetachedFromWindow() { resetTransform(); super.onDetachedFromWindow() }
    init {
        tag = "ime-position-editor"
        setWillNotDraw(false)
        setBackgroundColor(0x99000000.toInt())
        isClickable = true
        val top = handle("ime-position-height", "上下拖动调整键盘高度", true)
        addView(top, LayoutParams(-1, dp(32), Gravity.TOP))
        val bottom = handle("ime-position-raise", "上下拖动调整底部抬高", false)
        addView(bottom, LayoutParams(-1, dp(32), Gravity.BOTTOM))
        for (left in listOf(true, false)) {
            var downX = 0f
            var startInset = 0
            addView(View(context).apply {
                tag = if (left) "ime-position-left" else "ime-position-right"
                contentDescription = "左右拖动对称收窄按键区域"
                setOnTouchListener { _, event ->
                    when(event.actionMasked) {
                        MotionEvent.ACTION_DOWN -> { downX = event.rawX; startInset = prefs.getInt("keyboard_side_inset_dp", 0); parent.requestDisallowInterceptTouchEvent(true) }
                        MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                            val delta = (event.rawX - downX) / density * if(left) 1 else -1
                            prefs.edit().putInt("keyboard_side_inset_dp", (startInset + delta).toInt().coerceIn(0,64)).apply()
                            preview()
                        }
                        MotionEvent.ACTION_CANCEL -> { prefs.edit().putInt("keyboard_side_inset_dp", startInset).apply(); preview() }
                    }
                    true
                }
            }, LayoutParams(dp(32), dp(80), Gravity.CENTER_VERTICAL or if(left) Gravity.LEFT else Gravity.RIGHT))
        }
        addView(status, LayoutParams(-1, dp(32), Gravity.TOP).apply { topMargin = dp(30) })
        val actions = LinearLayout(context).apply { gravity = Gravity.CENTER }
        fun action(symbol: String, title: String, id: String, run: () -> Unit) {
            actions.addView(TextView(context).apply {
                text = "$symbol\n$title"; textSize = 22f; gravity = Gravity.CENTER
                setTextColor(Color.WHITE); contentDescription = title; tag = id
                isFocusable = true; setOnClickListener { run() }
            }, LinearLayout.LayoutParams(0, dp(88), 1f))
        }
        action("↶", "重置", "ime-position-reset") {
            prefs.edit().remove("keyboard_height_dp").remove("keyboard_raise_dp").remove("keyboard_side_inset_dp").apply()
            preview()
        }
        action("×", "取消", "ime-position-cancel") {
            prefs.edit().apply {
                if (hadHeight) putInt("keyboard_height_dp", originalHeight) else remove("keyboard_height_dp")
                if (hadRaise) putInt("keyboard_raise_dp", originalRaise) else remove("keyboard_raise_dp")
                if (hadInset) putInt("keyboard_side_inset_dp", originalInset) else remove("keyboard_side_inset_dp")
            }.apply()
            onPreview(); onClose()
        }
        action("✓", "确定", "ime-position-confirm") { onClose() }
        addView(actions, LayoutParams(-1, dp(88), Gravity.CENTER).apply { leftMargin = dp(24); rightMargin = dp(24) })
        updateStatus()
    }
    private fun updateStatus() {
        status.text = "高度 ${OpenLessImeService.panelHeightDp(context)} · 底部抬高 ${OpenLessImeService.raiseHeightDp(context)}\n左右内收 ${prefs.getInt("keyboard_side_inset_dp", 0)} · 拖动两侧收窄按键"
    }
    private fun preview() { updateStatus(); onPreview(); invalidate() }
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
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                    if (previewPanel == null) return@setOnTouchListener true
                    val delta = (downY - event.rawY) / density
                    val size = (startHeight + delta).coerceIn(220f, 420f)
                    val raise = (startRaise + delta).coerceIn(0f, 120f)
                    if (event.actionMasked == MotionEvent.ACTION_MOVE) {
                        if (height) previewPanel?.scaleY = size / startHeight else previewPanel?.translationY = (startRaise - raise) * density
                    } else {
                        resetTransform()
                        if (height) prefs.edit().putInt("keyboard_height_dp", size.toInt()).apply()
                        else prefs.edit().putInt("keyboard_raise_dp", raise.toInt()).apply()
                        parent?.requestDisallowInterceptTouchEvent(false)
                        preview()
                    }
                }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> {
                    resetTransform(); parent?.requestDisallowInterceptTouchEvent(false)
                }
            }
            true
        }
    }
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        for (y in listOf(dp(10), height - dp(18))) {
            repeat(3) { i -> canvas.drawLine(width / 2f - dp(16), (y + dp(i * 3)).toFloat(), width / 2f + dp(16), (y + dp(i * 3)).toFloat(), paint) }
        }
        for (x in listOf(dp(10), width - dp(16))) {
            repeat(3) { i -> canvas.drawLine((x + dp(i * 3)).toFloat(), height / 2f - dp(14), (x + dp(i * 3)).toFloat(), height / 2f + dp(14), paint) }
        }
    }
}
