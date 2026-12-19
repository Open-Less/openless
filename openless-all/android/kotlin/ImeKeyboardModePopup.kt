package com.openless.app

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/**
 * Compact keyboard-mode/form popup (Xiaoyi IME style): a vertical list of keyboard
 * modes on top, a horizontal grey row of keyboard forms below. Contains only this
 * IME's own modes/forms — never a switch to another system input method.
 */
internal class ImeKeyboardModePopup(
    context: Context,
    palette: ImePalette,
    selectedMode: String,
    selectedForm: ImeKeyboardForm,
    onMode: (String) -> Unit,
    onForm: (ImeKeyboardForm) -> Unit,
    onDismiss: () -> Unit = {},
) : LinearLayout(context) {

    /** Transparent scrim sharing the popup tag: taps outside the card land here. */
    private val scrim = View(context).apply {
        tag = "ime-keyboard-mode-popup-scrim"
        setBackgroundColor(android.graphics.Color.TRANSPARENT)
        isClickable = true
        setOnClickListener { onDismiss() }
    }

    init {
        tag = "ime-keyboard-mode-popup"
        orientation = VERTICAL
        val density = resources.displayMetrics.density
        fun dp(value: Int) = (value * density).toInt()
        fun dpf(value: Float) = value * density
        background = GradientDrawable().apply {
            cornerRadius = dpf(12f)
            setColor(palette.key)
            setStroke(dp(1), palette.separator)
        }
        elevation = dpf(6f)
        // Tighter card margins so the form row below the mode list stays on screen.
        setPadding(dp(4), dp(3), dp(4), dp(3))

        // Top: vertical list of keyboard modes (normal rows, no grid).
        val modeColumn = LinearLayout(context).apply {
            tag = "ime-keyboard-mode-list"
            orientation = VERTICAL
        }
        val activeMode = if (selectedMode == "english") "pinyin26" else selectedMode
        ImeKeyboardChoices.all.forEach { choice ->
            val active = choice.id == activeMode
            val row = TextView(context).apply {
                tag = "ime-keyboard-mode-${choice.id}"
                text = choice.label
                gravity = Gravity.CENTER_VERTICAL
                isSingleLine = true
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(9, 12, 1, TypedValue.COMPLEX_UNIT_SP)
                setPadding(dp(8), dp(2), dp(8), dp(2))
                setTextColor(if (active) palette.accent else palette.text)
                setTypeface(typeface, if (active) Typeface.BOLD else Typeface.NORMAL)
                isSelected = active
                isClickable = true
                isFocusable = true
                contentDescription = "${choice.label}，${if (active) "已选中" else "点击切换"}"
                background = GradientDrawable().apply {
                    cornerRadius = dpf(6f)
                    setColor(if (active) (palette.accent and 0x00ffffff) or 0x18000000 else palette.key)
                }
                setOnClickListener { onMode(choice.id) }
            }
            modeColumn.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, dp(24)))
        }
        addView(modeColumn, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        // Divider between the mode list and the form row.
        addView(View(context).apply {
            setBackgroundColor(palette.separator)
        }, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)).apply { setMargins(dp(2), dp(2), dp(2), dp(2)) })

        // Bottom: horizontal grey row of keyboard forms.
        val formRow = LinearLayout(context).apply {
            tag = "ime-keyboard-form-list"
            orientation = HORIZONTAL
        }
        FormOption.all.forEach { form ->
            val active = form.matches(selectedForm)
            val cell = TextView(context).apply {
                tag = "ime-keyboard-form-${form.id}"
                text = form.label
                gravity = Gravity.CENTER
                isSingleLine = true
                maxLines = 1
                includeFontPadding = false
                setAutoSizeTextTypeUniformWithConfiguration(8, 11, 1, TypedValue.COMPLEX_UNIT_SP)
                setPadding(dp(1), dp(3), dp(1), dp(3))
                setTextColor(if (active) palette.accent else palette.secondaryText)
                setTypeface(typeface, if (active) Typeface.BOLD else Typeface.NORMAL)
                isSelected = active
                isClickable = true
                isFocusable = true
                contentDescription = "${form.label}模式，${if (active) "已选中" else "点击切换"}"
                background = GradientDrawable().apply {
                    cornerRadius = dpf(6f)
                    setColor(if (active) (palette.accent and 0x00ffffff) or 0x18000000 else palette.auxiliary)
                }
                setOnClickListener { onForm(form.form) }
            }
            formRow.addView(cell, LayoutParams(0, dp(30), 1f).apply {
                setMargins(dp(1), 0, dp(1), 0)
            })
        }
        addView(formRow, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    /**
     * The host supplies a 224dp card width; narrow the card itself so it never
     * crowds out the form row while keeping every mode/form label legible.
     */
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            return
        }
        val maxWidth = (MAX_CARD_WIDTH_DP * resources.displayMetrics.density).toInt()
        val width = minOf(MeasureSpec.getSize(widthMeasureSpec), maxWidth)
        super.onMeasure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), heightMeasureSpec)
    }

    /** Full-bleed transparent scrim wrapping the card; a tap anywhere outside dismisses. */
    internal fun attachTo(host: android.widget.FrameLayout, cardParams: FrameLayout.LayoutParams) {
        val wrap = FrameLayout(host.context).apply {
            tag = "ime-keyboard-mode-popup-wrap"
            isClickable = true
            addView(scrim, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
            addView(this@ImeKeyboardModePopup, cardParams)
        }
        host.addView(wrap, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    /** True while this popup is attached (inside its scrim wrap). */
    internal val attached: Boolean get() = parent != null

    private companion object {
        const val MAX_CARD_WIDTH_DP = 208
    }


    /** The four forms offered by the popup; 单手 maps to the current hand side. */
    internal data class FormOption(val id: String, val label: String, val form: ImeKeyboardForm) {
        fun matches(selected: ImeKeyboardForm): Boolean = when (id) {
            "normal" -> selected == ImeKeyboardForm.Normal
            "thumb" -> selected == ImeKeyboardForm.Split
            "onehand" -> selected == ImeKeyboardForm.Left || selected == ImeKeyboardForm.Right
            "floating" -> selected == ImeKeyboardForm.Floating
            else -> false
        }
        companion object {
            val all = listOf(
                FormOption("normal", "普通模式", ImeKeyboardForm.Normal),
                FormOption("thumb", "拇指模式", ImeKeyboardForm.Split),
                FormOption("onehand", "单手模式", ImeKeyboardForm.Right),
                FormOption("floating", "悬浮窗模式", ImeKeyboardForm.Floating),
            )
        }
    }
}
