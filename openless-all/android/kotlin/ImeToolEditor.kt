package com.openless.app

import android.content.Context
import android.text.Editable
import android.text.InputFilter
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** Upper extension only: no host connection or write authority lives in this view. */
internal class ImeToolEditor(
    context: Context,
    private val palette: ImePalette,
    private val polish: Boolean,
    private val sourceChanged: (String) -> Unit,
    generate: () -> Unit,
    send: () -> Unit,
    close: () -> Unit,
    styles: () -> Unit,
    language: (Boolean) -> Unit,
    sourceCursor: (Int) -> Unit = {},
) : LinearLayout(context) {
    // The editor is a real keyboard extension, not a header strip. Keep a stable
    // full-width viewport so multiline input and its controls are never clipped.
    companion object { const val HEIGHT_DP = 180 }
    private fun surface(color: Int, radius: Int) = android.graphics.drawable.GradientDrawable().apply {
        setColor(color); cornerRadius = dp(radius).toFloat()
    }
    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private var rendering = false
    private var pendingSource: String? = null
    val source = EditText(context).apply {
        tag = "ime-tool-source"; hint = if (polish) "输入待润色文字" else "输入待翻译文字"
        textSize = 15f; setTextColor(palette.text); setHintTextColor(palette.secondaryText)
        setSingleLine(false); maxLines = 2; filters = arrayOf(InputFilter.LengthFilter(1024))
        showSoftInputOnFocus = false
        background = surface(palette.surface, 10)
        setPadding(dp(8), 0, dp(8), 0)
        includeFontPadding = false
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        setOnTouchListener { _, event ->
            if(event.actionMasked==android.view.MotionEvent.ACTION_UP) post {
                sourceCursor(text.toString().codePointCount(0,selectionStart.coerceIn(0,length())))
            }
            false
        }
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE or android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {
                if (!rendering) { pendingSource=s.toString(); cancelMode=false; sendButton.isEnabled=false; sourceChanged(s.toString()) }
            }
            override fun afterTextChanged(s: Editable?) = Unit
        })
    }
    private var cancelMode = false
    private var awaitingPolish = false
    private val polishStatus = TextView(context).apply {
        tag = "ime-tool-polish-status"
        textSize = 12f
        setTextColor(palette.secondaryText)
        gravity = Gravity.CENTER
        maxLines = 2
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private fun button(title: String, id: String, action: () -> Unit) = Button(context).apply {
        text = title; tag = id; textSize = 12f; setPadding(0, 0, 0, 0)
        background = null; stateListAnimator = null
        minimumWidth = 0; minimumHeight = 0; maxLines = 1
        setAutoSizeTextTypeUniformWithConfiguration(10, 13, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
        setTextColor(palette.accent); setOnClickListener { action() }
    }
    private val sendButton = button("➤", "ime-tool-send") {
        if (polish && !cancelMode) { awaitingPolish=true; generate() } else send()
    }.apply { contentDescription = "发送" }
    init {
        tag = if (polish) "ime-polish-extension" else "ime-translation-extension"
        orientation = VERTICAL
        background = surface(palette.key, 16)
        elevation = dp(4).toFloat()
        clipToOutline = true
        setPadding(dp(8), 0, dp(8), dp(5))
        val header = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        if (polish) {
            header.addView(button("选择风格包", "ime-tool-styles", styles), LayoutParams(dp(96), -1))
        } else {
            header.addView(button("目标语言", "ime-tool-target-language") { language(false) }, LayoutParams(0, -1, 1f))
        }
        if (polish) header.addView(polishStatus, LayoutParams(0, -1, 1f))
        else header.addView(View(context), LayoutParams(0, 1, 1f))
        header.addView(button("×", "ime-tool-close", close).apply {
            contentDescription = "关闭扩展区"; setTextColor(palette.text)
            setAutoSizeTextTypeWithDefaults(TextView.AUTO_SIZE_TEXT_TYPE_NONE); textSize = 22f
        }, LayoutParams(dp(40), -1))
        addView(header, LayoutParams(-1, dp(38)))
        fun line(content: View, action: Button) {
            val row = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
            row.addView(content, LayoutParams(0, -1, 1f))
            row.addView(action, LayoutParams(dp(68), dp(38)).apply { marginStart = dp(4) })
            addView(row, LayoutParams(-1, 0, 1f))
        }
        line(source, sendButton)
        sendButton.background = surface(palette.accent, 12)
        sendButton.setTextColor(android.graphics.Color.WHITE)
        sendButton.alpha = .45f
    }
    fun render(state: ImeStudioState, blocked: Boolean) {
        // Older worker publications must not overwrite a newer EditText edit.
        // The matching source publication acknowledges the latest local edit.
        if(pendingSource==state.raw) pendingSource=null
        if (pendingSource==null && source.text.toString() != state.raw) {
            rendering = true
            try { source.setText(state.raw); source.setSelection(source.length()) } finally { rendering = false }
        }
        if (polish && awaitingPolish && state.raw.isEmpty() && !state.aiBusy) { cancelMode=true; awaitingPolish=false }
        if (polish && cancelMode && state.raw.isNotEmpty()) cancelMode=false
        if (polish) polishStatus.text = if (state.aiBusy) "正在润色…" else state.aiStatus
        if (!polish) findViewWithTag<Button>("ime-tool-target-language").text = state.target
        sendButton.text = if (polish && cancelMode && !state.aiBusy) "×" else "➤"
        sendButton.contentDescription = if (polish && cancelMode && !state.aiBusy) "取消" else "发送"
        source.isEnabled = !blocked
        sendButton.isEnabled = pendingSource==null && !blocked && !state.aiBusy && (if(polish) state.raw.isNotBlank() || cancelMode else state.raw.isNotBlank())
        sendButton.alpha = if (sendButton.isEnabled) 1f else .45f
    }
}
