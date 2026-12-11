package com.openless.app

import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.ViewGroup
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView

/** Draft editing bar hosting a caller-owned EditText with confirm/cancel controls. */
internal class ImeDraftBar(
    context: Context,
    private val palette: ImePalette,
    private val editor: EditText,
    private val onCancel: () -> Unit,
    private val onConfirm: () -> Unit,
    private val onFeedback: () -> Unit = {},
) : LinearLayout(context) {

    val status: TextView = TextView(context)
    val cancel: TextView = TextView(context)
    val confirm: TextView = TextView(context)

    private var submitting = false
    private var focusToken = 0
    private var pendingFocus: Runnable? = null

    init {
        orientation = VERTICAL
        setPadding(dp(16), dp(10), dp(16), dp(8))
        setBackgroundColor(palette.surface)
        isClickable = true

        (editor.parent as? ViewGroup)?.removeView(editor)
        styleEditor(editor)
        addView(
            editor,
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT),
        )

        stylePill(cancel, fill = palette.auxiliary, textColor = palette.text)
        cancel.text = "取消"
        cancel.contentDescription = "取消草稿"

        status.apply {
            textSize = 13f
            gravity = Gravity.CENTER
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setTextColor(palette.secondaryText)
        }

        stylePill(confirm, fill = palette.accent, textColor = palette.surface)
        confirm.text = "确认"
        confirm.contentDescription = "确认草稿"

        cancel.setOnClickListener { onCancelClicked() }
        confirm.setOnClickListener { onConfirmClicked() }

        val row = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        row.addView(cancel, LayoutParams(dp(84), dp(36)))
        row.addView(
            status,
            LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f).apply {
                marginStart = dp(8)
                marginEnd = dp(8)
            },
        )
        row.addView(confirm, LayoutParams(dp(84), dp(36)))
        addView(
            row,
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(8)
            },
        )
    }

    fun render(
        message: String,
        isError: Boolean,
        submitting: Boolean,
        confirmAccent: Int = palette.accent,
    ) {
        this.submitting = submitting
        status.text = message
        status.setTextColor(if (isError) palette.error else palette.secondaryText)
        status.contentDescription = message.takeIf { isError && it.isNotBlank() }
        status.importantForAccessibility = if (isError && message.isNotBlank()) {
            IMPORTANT_FOR_ACCESSIBILITY_YES
        } else {
            IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
        stylePill(confirm, fill = confirmAccent, textColor = palette.surface)
        setControlsEnabled(!submitting)
    }

    fun cancelInteractions() {
        invalidatePendingFocus()
        cancel.isPressed = false
        confirm.isPressed = false
        cancel.cancelPendingInputEvents()
        confirm.cancelPendingInputEvents()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        postEditorFocus()
    }

    override fun onDetachedFromWindow() {
        invalidatePendingFocus()
        super.onDetachedFromWindow()
    }

    private fun onCancelClicked() {
        if (submitting || !cancel.isEnabled) return
        onFeedback()
        onCancel()
    }

    private fun onConfirmClicked() {
        if (submitting || !confirm.isEnabled) return
        onFeedback()
        onConfirm()
    }

    private fun postEditorFocus() {
        invalidatePendingFocus()
        val token = focusToken
        val runnable = Runnable {
            if (token != focusToken) return@Runnable
            if (!isAttachedToWindow) return@Runnable
            if (editor.parent !== this) return@Runnable
            editor.requestFocus()
        }
        pendingFocus = runnable
        editor.post(runnable)
    }

    private fun invalidatePendingFocus() {
        focusToken++
        pendingFocus?.let { runnable ->
            editor.removeCallbacks(runnable)
            pendingFocus = null
        }
    }

    private fun setControlsEnabled(enabled: Boolean) {
        cancel.isEnabled = enabled
        confirm.isEnabled = enabled
        cancel.alpha = if (enabled) 1f else 0.45f
        confirm.alpha = if (enabled) 1f else 0.45f
        if (!enabled) {
            cancel.isPressed = false
            confirm.isPressed = false
            cancel.cancelPendingInputEvents()
            confirm.cancelPendingInputEvents()
        }
    }

    private fun styleEditor(edit: EditText) {
        edit.setTextColor(palette.text)
        edit.background = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(10).toFloat()
            setColor(palette.key)
            setStroke(dp(1), palette.separator)
        }
        edit.setPadding(dp(12), dp(8), dp(12), dp(8))
    }

    private fun stylePill(view: TextView, fill: Int, textColor: Int) {
        view.apply {
            textSize = 15f
            gravity = Gravity.CENTER
            setTextColor(textColor)
            setTypeface(typeface, android.graphics.Typeface.BOLD)
            background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = dp(18).toFloat()
                setColor(fill)
            }
            isClickable = true
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()
}
