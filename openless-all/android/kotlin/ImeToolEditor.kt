package com.openless.app

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.text.Editable
import android.text.InputFilter
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.PopupWindow
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import java.util.Locale

/** Target-language name in the view's interface locale, not the raw code. */
internal fun imeLocalizedLanguageName(resources: android.content.res.Resources, code: String): String {
    val tag = code.trim().replace('_', '-').substringBefore('-')
    if (tag.isEmpty()) return code
    val uiLocale = resources.configuration.locales[0]
    return Locale.forLanguageTag(tag).getDisplayLanguage(uiLocale).ifBlank { code }
}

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
    companion object {
        // Tight raised strip: one compact control row plus a two-line source row.
        // Still tall enough for two lines of 15sp input without clipping, but far
        // shorter than the half-screen editor it used to be.
        const val HEIGHT_DP = 112
        private const val STYLE_ROW_DP = 34
        private const val STYLE_MAX_ROWS = 3
    }
    internal val isTranslation get() = !polish

    private fun surface(color: Int, radius: Int) = android.graphics.drawable.GradientDrawable().apply {
        setColor(color); cornerRadius = dp(radius).toFloat()
    }
    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private var rendering = false
    private var pendingSource: String? = null
    private val translationLine = TextView(context).apply {
        tag = "ime-tool-translation-line"
        gravity = Gravity.CENTER_VERTICAL or Gravity.START
        setPadding(dp(8), 0, dp(8), 0)
        maxLines = 2
        ellipsize = android.text.TextUtils.TruncateAt.END
        textSize = 13f
        setTextColor(palette.text)
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    }
    val source = EditText(context).apply {
        tag = "ime-tool-source"; hint = if (polish) "输入待润色文字" else "输入待翻译文字"
        textSize = 15f; setTextColor(palette.text); setHintTextColor(palette.secondaryText)
        setSingleLine(false); maxLines = 2; filters = arrayOf(InputFilter.LengthFilter(1024))
        showSoftInputOnFocus = false
        background = null
        setPadding(dp(14), 0, dp(4), 0)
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
                if (!rendering && !polish) translationLine.text = ""
                if (!rendering) { pendingSource=s.toString(); cancelMode=false; statusController.onSourceEdited(); sendButton.isEnabled=false; sendButton.contentDescription="发送不可用，文字同步中"; sourceChanged(s.toString()) }
            }
            override fun afterTextChanged(s: Editable?) = Unit
        })
    }
    private var cancelMode = false
    private var awaitingPolish = false
    private var styleMenu: PopupWindow? = null
    private var styleRequest = 0
    private var pickedStyleName: String? = null
    private var styleDefaultRequested = false
    private val polishStatus = TextView(context).apply {
        tag = "ime-tool-polish-status"
        textSize = 12f
        setTextColor(palette.secondaryText)
        gravity = Gravity.CENTER
        maxLines = 2
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    private val statusController = ImeToolStatusController(polish)

    private fun button(title: String, id: String, action: () -> Unit) = Button(context).apply {
        text = title; tag = id; textSize = 12f; setPadding(0, 0, 0, 0)
        background = null; stateListAnimator = null
        minimumWidth = 0; minimumHeight = 0; maxLines = 1
        setAutoSizeTextTypeUniformWithConfiguration(10, 13, 1, android.util.TypedValue.COMPLEX_UNIT_SP)
        setTextColor(palette.accent); setOnClickListener { action() }
    }
    private val sendButton = button("➤", "ime-tool-send") {
        if (polish && !cancelMode) { awaitingPolish=true; statusController.begin(); generate() } else send()
    }.apply { contentDescription = "发送" }
    init {
        tag = if (polish) "ime-polish-extension" else "ime-translation-extension"
        orientation = VERTICAL
        background = null
        setPadding(dp(10), 0, dp(10), dp(5))
        val header = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        if (polish) {
            header.addView(button("选择风格包", "ime-tool-styles", styles), LayoutParams(dp(96), -1))
        } else {
            header.addView(button(localizedLanguageName("en"), "ime-tool-target-language") { language(false) }.apply {
                gravity = Gravity.CENTER_VERTICAL or Gravity.START
                background = surface(palette.auxiliary, 18)
                setPadding(dp(12), 0, dp(12), 0)
                setTextColor(palette.text)
                val indicator = object : android.graphics.drawable.Drawable() {
                    private val ink = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply { color = palette.text }
                    override fun draw(canvas: android.graphics.Canvas) {
                        val w = bounds.width().toFloat()
                        canvas.drawPath(android.graphics.Path().apply {
                            moveTo(0f, w * .32f); lineTo(w, w * .32f); lineTo(w / 2, w * .8f); close()
                        }, ink)
                    }
                    override fun setAlpha(alpha: Int) { ink.alpha = alpha }
                    override fun setColorFilter(filter: android.graphics.ColorFilter?) { ink.colorFilter = filter }
                    override fun getOpacity() = android.graphics.PixelFormat.TRANSLUCENT
                }.apply { setBounds(0, 0, dp(9), dp(9)) }
                setCompoundDrawablesRelative(null, null, indicator, null)
                compoundDrawablePadding = dp(4)
                maxWidth = dp(180)
            }, LayoutParams(LayoutParams.WRAP_CONTENT, dp(32)))
        }
        if (polish) header.addView(polishStatus, LayoutParams(0, -1, 1f))
        else header.addView(translationLine, LayoutParams(0, -1, 1f))
        header.addView(button("×", "ime-tool-close", close).apply {
            background = surface(palette.auxiliary, 16)
            contentDescription = "关闭扩展区"; setTextColor(palette.text)
            setAutoSizeTextTypeWithDefaults(TextView.AUTO_SIZE_TEXT_TYPE_NONE); textSize = 22f
        }, LayoutParams(dp(32), dp(32)))
        addView(header, LayoutParams(-1, dp(38)))
        if (polish) showStyleDefaultLabel()
        fun line(content: View, action: Button) {
            val row = LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                background = surface(palette.key, 28)
            }
            row.addView(content, LayoutParams(0, -1, 1f))
            row.addView(action, LayoutParams(dp(44), dp(44)).apply { marginEnd = dp(4) })
            addView(row, LayoutParams(-1, 0, 1f).apply { topMargin = dp(5) })
        }
        line(source, sendButton)
        sendButton.setAutoSizeTextTypeWithDefaults(TextView.AUTO_SIZE_TEXT_TYPE_NONE)
        sendButton.textSize = 20f
        sendButton.setTextColor(palette.accent)
        sendButton.alpha = .45f
    }

    override fun onDetachedFromWindow() {
        dismissStyleMenu()
        super.onDetachedFromWindow()
    }

    internal fun dismissStyleMenu() {
        ++styleRequest
        styleMenu?.let { if (it.isShowing) it.dismiss() }
        styleMenu = null
    }

    /** Before any pick, the style button names the user's active (default) pack. */
    private fun showStyleDefaultLabel() {
        if (styleDefaultRequested) return
        styleDefaultRequested = true
        ImeStylePicker.enabledStyles().whenComplete { rows, error -> post {
            if (error != null || rows.isNullOrEmpty() || pickedStyleName != null) return@post
            val active = rows.firstOrNull { it.optBoolean("active") } ?: rows.firstOrNull()
            val name = active?.optString("name")?.takeIf { it.isNotEmpty() }
            if (name != null) findViewWithTag<Button>("ime-tool-styles")?.text = name
        } }
    }

    private fun localizedLanguageName(code: String) = imeLocalizedLanguageName(resources, code)

    /**
     * Compact dropdown below the style button. It is a small floating list that
     * only covers a few rows, never a page replacement that hides the editor or
     * the keyboard body underneath; every style name stays on one line and is
     * ellipsized at the end so long names cannot grow the list.
     */
    fun showStyleMenu(valid: () -> Boolean, selected: (String) -> Unit) {
        if (styleMenu?.isShowing == true) { dismissStyleMenu(); return }
        val anchor = findViewWithTag<Button>("ime-tool-styles") ?: return
        val token = ++styleRequest
        ImeStylePicker.enabledStyles().whenComplete { rows, error ->
            post {
                if (token != styleRequest || !valid() || !isAttachedToWindow || !anchor.isShown) return@post
                // No local catalog: keep honoring the host-owned picker/notice.
                val list = rows.orEmpty()
                if (error != null || list.isEmpty()) {
                    Toast.makeText(context, "暂无可用风格包，请先在设置中配置", Toast.LENGTH_SHORT).show()
                    return@post
                }
                if (pickedStyleName == null) {
                    val defaultName = (list.firstOrNull { it.optBoolean("active") } ?: list.firstOrNull())
                        ?.optString("name")?.takeIf { it.isNotEmpty() }
                    if (defaultName != null) anchor.text = defaultName
                }
                val rowHeight = dp(STYLE_ROW_DP)
                val menu = LinearLayout(context).apply {
                    tag = "ime-tool-style-menu"
                    orientation = VERTICAL
                    setPadding(dp(6), dp(4), dp(6), dp(4))
                    // Rounded white sheet lives on the scroll container below so
                    // the corners stay put while the rows scroll underneath.
                }
                list.forEach { row ->
                    val name = row.optString("name")
                    val active = row.optBoolean("active")
                    menu.addView(TextView(context).apply {
                        tag = "ime-tool-style-" + row.optString("id")
                        text = (if (active) "✓  " else "     ") + name
                        contentDescription = name
                        textSize = 13f
                        gravity = Gravity.CENTER_VERTICAL or Gravity.START
                        // Dark text stays readable on the white sheet in dark mode.
                        setTextColor(if (active) palette.accent else 0xE6000000.toInt())
                        includeFontPadding = false
                        isSingleLine = true
                        maxLines = 1
                        ellipsize = TextUtils.TruncateAt.END
                        setPadding(dp(8), 0, dp(8), 0)
                        setOnClickListener {
                            if (isAttachedToWindow) {
                                val id = row.optString("id")
                                val pickedName = row.optString("name")
                                if (pickedName.isNotEmpty()) {
                                    pickedStyleName = pickedName
                                    anchor.text = pickedName
                                }
                                dismissStyleMenu()
                                if (valid() && id.isNotEmpty()) selected(id)
                            }
                        }
                    }, LinearLayout.LayoutParams(-1, rowHeight))
                }
                val scroll = ScrollView(context).apply {
                    tag = "ime-tool-style-scroll"
                    isVerticalScrollBarEnabled = false
                    // Resident rounded corners: the sheet outline belongs to the
                    // scroll container and clips scrolled rows to it.
                    background = surface(Color.WHITE, 12)
                    clipToOutline = true
                    addView(menu, ViewGroup.LayoutParams(-1, -2))
                }
                // Width hugs the widest style name instead of a fixed column.
                menu.measure(
                    View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
                    View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
                )
                val menuWidth = minOf(
                    menu.measuredWidth,
                    resources.displayMetrics.widthPixels - dp(16),
                )
                val visibleRows = minOf(list.size, STYLE_MAX_ROWS)
                val popupHeight = visibleRows * rowHeight + dp(8)
                // Never focusable: a focusable popup steals window focus from the
                // IME window, which makes the system dismiss the keyboard (and with
                // it the polish strip). Keep the strip intact and float a dismissible
                // overlay above it instead.
                val popup = PopupWindow(scroll, menuWidth, popupHeight, false).apply {
                    elevation = dp(8).toFloat()
                    isOutsideTouchable = true
                    setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
                }
                popup.setOnDismissListener { if (styleMenu === popup) styleMenu = null }
                styleMenu = popup
                val anchorHeight = anchor.height.takeIf { it > 0 } ?: dp(STYLE_ROW_DP)
                val onScreen = IntArray(2).also(anchor::getLocationOnScreen)
                val gap = dp(4)
                // 选包框限键盘内下移：以锚点窗口内底边为键盘下界（而非整屏高度），
                // 键盘下方空间不足时翻到锚点上方，始终不越出 IME 窗口。
                val windowLoc = IntArray(2).also(anchor::getLocationInWindow)
                val keyboardBottomOnScreen = onScreen[1] - windowLoc[1] + anchor.rootView.height
                val spaceBelow = keyboardBottomOnScreen - (onScreen[1] + anchorHeight)
                val flipYoff = -(anchorHeight + popupHeight + gap)
                val yoff = if (spaceBelow >= popupHeight + gap) 0
                    else if (anchor.rootView.height > 0) maxOf(flipYoff, -(anchorHeight + windowLoc[1]))
                    else flipYoff
                popup.showAsDropDown(anchor, 0, yoff)
            }
        }
    }

    fun render(state: ImeStudioState, blocked: Boolean, voiceBusy: Boolean = false) {
        // Older worker publications must not overwrite a newer EditText edit.
        // The matching source publication acknowledges the latest local edit.
        if(pendingSource==state.raw) pendingSource=null
        if (pendingSource==null && source.text.toString() != state.raw) {
            rendering = true
            try {
                source.setText(state.raw)
                val text = source.text.toString()
                val count = text.codePointCount(0, text.length)
                val cursor = if (state.cursor < 0) count else state.cursor.coerceAtMost(count)
                source.setSelection(text.offsetByCodePoints(0, cursor))
            } finally { rendering = false }
        }
        if (polish && awaitingPolish && state.raw.isEmpty() && !state.aiBusy) { awaitingPolish=false }
        if (polish && cancelMode && state.raw.isNotEmpty()) cancelMode=false
        val statusOverride = statusController.update(state)
        if (!polish) {
            val current = !blocked && pendingSource == null && state.raw.isNotBlank()
            val preview = state.preview?.takeIf { current && it.isNotBlank() }
            translationLine.text = when {
                !current -> ""
                preview != null -> preview
                state.status.startsWith("等待翻译") -> "等待翻译…"
                else -> state.status
            }
            translationLine.paint.isUnderlineText = preview != null
            translationLine.setTextColor(if (preview == null) palette.secondaryText else palette.text)
        }
        cancelMode = statusController.cancelling
        if (polish) polishStatus.text = if (state.aiBusy) "正在润色…" else statusOverride ?: state.aiStatus
        if (!polish) findViewWithTag<Button>("ime-tool-target-language")?.apply {
            gravity = Gravity.CENTER_VERTICAL or Gravity.START
            text = localizedLanguageName(state.target)
        }
        val cancelling = polish && cancelMode && !state.aiBusy
        sendButton.text = if (cancelling) "×" else "➤"
        sendButton.contentDescription = when {
            cancelling -> "取消"
            blocked -> "发送不可用，当前输入框不可用"
            voiceBusy -> "发送不可用，语音处理中"
            state.aiBusy -> "发送不可用，正在处理"
            pendingSource != null -> "发送不可用，文字同步中"
            state.raw.isBlank() -> "发送不可用，请输入文字"
            else -> "发送"
        }
        source.isEnabled = !blocked
        // Cancel mirrors the host valid() guard: shown enabled only when the
        // guard would actually accept it; send truly disabled with a spoken reason.
        sendButton.isEnabled = (pendingSource==null && !blocked && !voiceBusy && !state.aiBusy && state.raw.isNotBlank()) ||
            (cancelling && !blocked && !voiceBusy)
        sendButton.alpha = if (sendButton.isEnabled) 1f else .45f
    }

    /**
     * Voice-busy transitions arrive without a studio render. Repaint only the
     * send button's enabled state and spoken reason from local flags — the
     * source text itself is never copied into either.
     */
    internal fun renderBusyState(blocked: Boolean, voiceBusy: Boolean, aiBusy: Boolean) {
        if (blocked) translationLine.text = ""
        statusController.updateBusy(aiBusy)
        cancelMode = statusController.cancelling
        val cancelling = polish && cancelMode && !aiBusy
        sendButton.text = if (cancelling) "×" else "➤"
        sendButton.contentDescription = when {
            cancelling -> "取消"
            blocked -> "发送不可用，当前输入框不可用"
            voiceBusy -> "发送不可用，语音处理中"
            aiBusy -> "发送不可用，正在处理"
            pendingSource != null -> "发送不可用，文字同步中"
            source.text.isBlank() -> "发送不可用，请输入文字"
            else -> "发送"
        }
        sendButton.isEnabled = (pendingSource==null && !blocked && !voiceBusy && !aiBusy && source.text.isNotBlank()) ||
            (cancelling && !blocked && !voiceBusy)
        sendButton.alpha = if (sendButton.isEnabled) 1f else .45f
    }
}
