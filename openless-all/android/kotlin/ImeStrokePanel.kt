package com.openless.app

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.text.SpannableString
import android.text.Spanned
import android.text.style.RelativeSizeSpan
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/** Stroke, number, and symbol input panel with punctuation rail and candidate strip. */
internal class ImeStrokePanel(
    context: Context,
    private val palette: ImePalette,
    header: View,
    private val englishUi: Boolean,
    private val onCommand: (String) -> Unit,
    private val onText: (String) -> Unit,
    private val onPunctuationPage: (Int) -> Unit,
    private val onFeedback: () -> Unit = {},
    interactionPolicy: ImeInteractionPolicy = ImeInteractionPolicy.DEFAULT,
    private val onKeyboardChoice: (String) -> Unit = {},
) : LinearLayout(context) {

    internal data class Candidate(val label: String, val select: () -> Unit)

    private enum class Geometry { STROKE, NUMBER, SYMBOL }

    private var policy = interactionPolicy
    private val strip = ImeCandidateStrip(context, palette, englishUi) { expanded -> setExpandedOverlay(expanded) }
    private val clearPreedit = ImeActionButton(
        context,
        palette,
        "✕",
        description = ui("清除输入", "Clear input"),
        onAction = { onCommand("clear") },
        onFeedback = onFeedback,
        interactionPolicy = policy,
    ).apply {
        textSize = 15f
        setTextColor(palette.secondaryText)
    }
    private val strokePreview = TextView(context).apply {
        tag = "ime-stroke-preedit"
        textSize = 17f
        gravity = Gravity.CENTER_VERTICAL
        setTextColor(palette.accent)
        setSingleLine()
        ellipsize = android.text.TextUtils.TruncateAt.START
        visibility = GONE
    }
    private val divider = View(context).apply { setBackgroundColor(palette.separator) }
    private val bodyHost = FrameLayout(context)
    private val body = LinearLayout(context).apply { orientation = VERTICAL }
    private var modePopup: ImeKeyboardModePopup? = null

    private var geometry = Geometry.STROKE
    private var preeditText: CharSequence = ""
    private var symbolPage = 0
    private var symbolPageCount = 1
    private var symbols: List<String> = emptyList()
    private val fixedMarks = listOf("，", "。", "？", "！")
    private var blocked = false
    private var expandedOverlay: View? = null
    private var lastCandidates: List<Candidate> = emptyList()

    private val keys = mutableListOf<ImeActionButton>()
    private var symbolKeys = emptyList<ImeActionButton>()
    private var symbolPageLabel: TextView? = null

    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        setPadding(dp(4), dp(4), dp(4), dp(4))
        // Stroke is its own keyboard page: keep the shared toolbar in its
        // closed (logo) state with live shortcuts, and on the same 54dp strip
        // as the typing/clipboard keyboards so the header never resizes.
        (header as? ImeKeyboardHeader)?.apply {
            setCandidatesActive(false)
            setPanelExpanded(false)
        }
        addView(header, LayoutParams(LayoutParams.MATCH_PARENT, dp(54)))

        val candidateRow = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        candidateRow.addView(strokePreview, LayoutParams(0, LayoutParams.MATCH_PARENT, .52f))
        candidateRow.addView(strip, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
        clearPreedit.visibility = INVISIBLE
        candidateRow.addView(clearPreedit, LayoutParams(dp(38), LayoutParams.MATCH_PARENT))
        addView(candidateRow, LayoutParams(LayoutParams.MATCH_PARENT, dp(42)))
        addView(divider, LayoutParams(LayoutParams.MATCH_PARENT, dp(1)))

        bodyHost.addView(body, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        addView(bodyHost, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))

        strip.setEmptyHint(ui("候选显示在这里", "Candidates appear here"))
        rebuildBody()
    }

    /** Updates labels, selection, candidates, and preedit; rebuilds body only on geometry change. */
    fun render(
        preedit: CharSequence,
        traditional: Boolean,
        numberMode: Boolean,
        symbolMode: Boolean,
        symbolPage: Int,
        symbolPageCount: Int,
        symbols: List<String>,
        punctuation: List<String>,
    ) {
        val nextGeometry = when {
            symbolMode -> Geometry.SYMBOL
            numberMode -> Geometry.NUMBER
            else -> Geometry.STROKE
        }

        this.preeditText = preedit
        this.symbolPage = symbolPage
        this.symbolPageCount = symbolPageCount.coerceAtLeast(1)
        this.symbols = symbols

        if (nextGeometry != geometry) {
            cancelInteractions()
            geometry = nextGeometry
            rebuildBody()
        } else {
            updateDynamicContent()
        }
        updatePreedit()
        if (stripCode != preeditText.toString()) {
            lastCandidates = emptyList()
            refreshStrip()
        }
        refreshBlockedVisuals()
    }

    fun submitCandidates(items: List<Candidate>) {
        lastCandidates = items
        refreshStrip()
    }

    fun applyInteractionPolicy(policy: ImeInteractionPolicy) {
        if (policy == this.policy) return
        cancelInteractions()
        this.policy = policy
        keys.forEach { it.applyInteractionPolicy(policy) }
        clearPreedit.applyInteractionPolicy(policy)
    }

    fun cancelInteractions() {
        dismissKeyboardModePopup()
        keys.forEach { it.cancelInteraction() }
        clearPreedit.cancelInteraction()
        strip.cancelInteractions()
    }

    fun setBlocked(blocked: Boolean) {
        this.blocked = blocked
        if (blocked) {
            dismissKeyboardModePopup()
            closeExpandedOverlay()
            keys.forEach { it.cancelInteraction() }
            clearPreedit.cancelInteraction()
        }
        refreshBlockedVisuals()
        if (!blocked) updateDynamicContent()
    }

    /** Compact mode/form popup, identical to the 26-key popup, raised above the bottom row. */
    internal fun showKeyboardModePopup() {
        if (blocked) return
        if (modePopup != null) { dismissKeyboardModePopup(); return }
        val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        val form = ImeKeyboardForm.entries.firstOrNull { it.name == prefs.getString("ime_keyboard_form", null) }
            ?: ImeKeyboardForm.Normal
        val popup = ImeKeyboardModePopup(context, palette, "stroke", form,
            onMode = { choice ->
                if (!blocked) { dismissKeyboardModePopup(); onKeyboardChoice(choice) }
            },
            onForm = { next ->
                if (!blocked) {
                    dismissKeyboardModePopup()
                    prefs.edit().putString("ime_keyboard_form", next.name).apply()
                }
            },
            onDismiss = { dismissKeyboardModePopup() })
        modePopup = popup
        val bottomRow = if (body.height > 0) body.height / 4 else dp(56)
        val params = FrameLayout.LayoutParams(
            (156 * resources.displayMetrics.density).toInt(),
            LayoutParams.WRAP_CONTENT,
            Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL,
        ).apply { bottomMargin = bottomRow }
        popup.attachTo(bodyHost, params)
        popup.post {
            val maxLift = (bodyHost.height - popup.height - dp(4)).coerceAtLeast(0)
            val lift = minOf(params.bottomMargin, maxLift)
            if (lift != params.bottomMargin) {
                params.bottomMargin = lift
                popup.layoutParams = params
                popup.requestLayout()
            }
            val card = popup.parent as? View ?: return@post
            card.translationY = 0f
        }
    }

    internal fun dismissKeyboardModePopup() {
        val popup = modePopup ?: return
        modePopup = null
        val wrap = popup.parent as? ViewGroup ?: return
        (wrap.parent as? ViewGroup)?.removeView(wrap) ?: bodyHost.removeView(wrap)
    }

    /** True while the mode/form popup is showing. */
    internal val keyboardModePopupShowing: Boolean get() = modePopup != null

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN && modePopup != null) {
            val popup = modePopup
            val inside = popup != null && run {
                val popupLoc = IntArray(2)
                val rootLoc = IntArray(2)
                popup.getLocationInWindow(popupLoc)
                getLocationInWindow(rootLoc)
                val x = event.x + rootLoc[0] - popupLoc[0]
                val y = event.y + rootLoc[1] - popupLoc[1]
                x >= 0 && x < popup.width && y >= 0 && y < popup.height
            }
            if (!inside) { dismissKeyboardModePopup(); return true }
        }
        return super.dispatchTouchEvent(event)
    }

    private fun rebuildBody() {
        closeExpandedOverlay()
        keys.clear()
        symbolKeys = emptyList()
        symbolPageLabel = null
        body.removeAllViews()
        when (geometry) {
            Geometry.STROKE -> buildStrokeBody()
            Geometry.NUMBER -> buildNumberBody()
            Geometry.SYMBOL -> buildSymbolBody()
        }
    }

    private fun buildStrokeBody() {
        // Xiaoyi-style five-column stroke board:
        //   col0 rows 1-3 merged punctuation rail, row 4 符号
        //   col1-3 3x3 white stroke keys with digit hints 1-9
        //   col4 backspace / 清空 / merged green Enter spanning rows 3-4
        //   row 4: 符号 | 中/英 | 空格 | 123 | merged Enter lower half
        val board = ImeFiveColumnBoard(context)
        board.addSlot(buildPunctuationRail(), col = 0, row = 0, rowSpan = 3)
        board.addSlot(commandKey("符号", ui("符号", "Symbols"), "symbols", labelSize = 16f).apply { tag = "ime-stroke-symbols" }, col = 0, row = 3)

        board.addSlot(strokeGlyphKey("1", "一", ui("横", "Horizontal stroke"), "h"), col = 1, row = 0)
        board.addSlot(strokeGlyphKey("4", "丶", ui("点", "Dot stroke"), "n"), col = 1, row = 1)
        board.addSlot(strokeGlyphKey("7", "分词", ui("分词", "Segment word"), "segment"), col = 1, row = 2)
        board.addSlot(languageButton(), col = 1, row = 3)

        board.addSlot(strokeGlyphKey("2", "丨", ui("竖", "Vertical stroke"), "s"), col = 2, row = 0)
        board.addSlot(strokeGlyphKey("5", "乛", ui("折", "Turning stroke"), "z"), col = 2, row = 1)
        board.addSlot(strokeTextKey("8", "：", ui("冒号", "Colon")), col = 2, row = 2)
        board.addSlot(spaceButton(), col = 2, row = 3)

        board.addSlot(strokeGlyphKey("3", "丿", ui("撇", "Left falling stroke"), "p"), col = 3, row = 0)
        board.addSlot(strokeGlyphKey("6", "通配", ui("通配符", "Wildcard"), "*"), col = 3, row = 1)
        board.addSlot(strokeTextKey("9", "；", ui("分号", "Semicolon")).apply { tag = "ime-stroke-semicolon" }, col = 3, row = 2)
        board.addSlot(commandKey("123", ui("数字与符号", "Numbers and symbols"), "numbers", labelSize = 16f).apply { tag = "ime-stroke-123" }, col = 3, row = 3)

        board.addSlot(commandKey("⌫", ui("退格", "Backspace"), "backspace", labelSize = 22f).apply { tag = "ime-stroke-backspace" }, col = 4, row = 0)
        board.addSlot(commandKey("清空", ui("清除笔画编码", "Clear stroke code"), "clear", labelSize = 15f).apply { tag = "ime-stroke-clear" }, col = 4, row = 1)
        board.addSlot(commandKey("回车", ui("回车", "Enter"), "enter", labelSize = 18f, accent = true).apply { tag = "ime-stroke-enter" }, col = 4, row = 2, rowSpan = 2)

        body.addView(board, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private fun strokeGlyphKey(digit: String, glyph: String, description: String, command: String): ImeActionButton =
        keyButton(
            label = "$digit\n$glyph",
            description = description,
            onAction = { onCommand(command) },
            labelSize = if (glyph.length == 1) 26f else 20f,
        ).apply { tag = "ime-stroke-key-$digit" }

    private fun strokeTextKey(digit: String, glyph: String, description: String): ImeActionButton =
        keyButton(
            label = "$digit\n$glyph",
            description = description,
            onAction = { onText(glyph) },
            labelSize = 22f,
        ).apply { tag = "ime-stroke-key-$digit" }

    private fun languageButton(): ImeActionButton {
        val key = keyButton(
            label = ui("中/英", "中/EN"),
            description = ui("中英文切换；长按或上滑选择键盘模式与形态", "Switch language; long press or swipe up for keyboard mode and form"),
            onAction = { onKeyboardChoice("english") },
            onHold = { showKeyboardModePopup() },
            onSwipeUp = { showKeyboardModePopup() },
            labelSize = 15f,
        )
        key.tag = "ime-stroke-language"
        key.globeIcon = true
        key.background = keyBackground(palette.auxiliary)
        return key
    }

    private fun buildPunctuationRail(): LinearLayout {
        val rail = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(2), dp(2), dp(2), dp(2))
            background = rounded(palette.key, dp(10))
        }
        rail.tag = "ime-stroke-punctuation"
        fixedMarks.forEach { mark ->
            keyButton(
                label = mark,
                description = ui("标点 $mark", "Punctuation $mark"),
                onAction = { onText(mark) },
                labelSize = 18f,
            ).also { key ->
                key.background = keyBackground(palette.key)
                rail.addView(key, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            }
        }
        return rail
    }

    private fun buildNumberBody() {
        val column = LinearLayout(context).apply { orientation = VERTICAL }
        val rows = listOf(
            listOf("@", "1", "2", "3") to commandKey("退格", ui("退格", "Backspace"), "backspace", repeat = true, labelSize = 15f),
            listOf(":", "4", "5", "6") to commandKey("回车", ui("回车", "Enter"), "enter", labelSize = 15f),
            listOf(",", "7", "8", "9") to commandKey("语音", ui("语音输入", "Voice input"), "voice", labelSize = 15f),
            listOf("+", "0", ".") to commandKey("符号", ui("符号", "Symbols"), "toggle_symbols", labelSize = 15f),
        )
        rows.forEach { (content, last) ->
            val row = LinearLayout(context).apply { gravity = Gravity.CENTER }
            content.forEach { label ->
                row.addView(
                    textKey(label, ui("输入 $label", "Type $label"), label, labelSize = 20f),
                    LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply { setMargins(dp(1), dp(1), dp(1), dp(1)) },
                )
            }
            val trailing = if (content.size == 3) {
                listOf(last, commandKey("返回", ui("返回笔画", "Back to stroke"), "back", labelSize = 15f))
            } else {
                listOf(last)
            }
            trailing.forEach { key ->
                row.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            }
            column.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        }
        body.addView(column, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private fun buildSymbolBody() {
        val column = LinearLayout(context).apply { orientation = VERTICAL }
        val items = symbolItems()
        val built = mutableListOf<ImeActionButton>()
        for (rowIndex in 0 until 3) {
            val row = LinearLayout(context).apply { gravity = Gravity.CENTER }
            for (columnIndex in 0 until 4) {
                val index = rowIndex * 4 + columnIndex
                val label = items.getOrNull(index).orEmpty()
                val key = keyButton(
                    label = label,
                    description = if (label.isEmpty()) "" else ui("输入 $label", "Type $label"),
                    onAction = { symbolItems().getOrNull(index)?.takeIf { it.isNotEmpty() }?.let(onText) },
                    labelSize = 19f,
                ).apply {
                    if (label.isEmpty()) {
                        visibility = INVISIBLE
                        isEnabled = false
                    }
                }
                built.add(key)
                row.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            }
            val command = listOf("backspace", "enter", "voice")[rowIndex]
            val label = listOf("退格", "回车", "语音")[rowIndex]
            row.addView(commandKey(label, label, command, repeat = rowIndex == 0, labelSize = 14f),
                LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply { setMargins(dp(1), dp(1), dp(1), dp(1)) })
            column.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        }
        symbolKeys = built

        val navRow = LinearLayout(context).apply { gravity = Gravity.CENTER }
        val navCells = listOf(
            commandKey("▲", ui("上一页", "Previous page"), "prev", labelSize = 13f),
            null,
            commandKey("▼", ui("下一页", "Next page"), "next", labelSize = 13f),
            commandKey("数字", ui("数字", "Numbers"), "toggle_symbols", labelSize = 14f),
            commandKey("返回", ui("返回笔画", "Back to stroke"), "back", labelSize = 14f),
        )
        navCells.forEach { key ->
            if (key != null) {
                navRow.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            } else {
                symbolPageLabel = TextView(context).apply {
                    text = pageIndicatorText()
                    gravity = Gravity.CENTER
                    setTextColor(palette.secondaryText)
                    textSize = 13f
                    isClickable = false
                    isFocusable = false
                    contentDescription = pageIndicatorDescription()
                }
                navRow.addView(symbolPageLabel, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            }
        }
        column.addView(navRow, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        body.addView(column, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private fun updateDynamicContent() {
        when (geometry) {
            Geometry.STROKE, Geometry.NUMBER -> Unit
            Geometry.SYMBOL -> {
                val items = symbolItems()
                symbolKeys.forEachIndexed { index, key ->
                    val label = items.getOrNull(index).orEmpty()
                    key.text = label
                    key.contentDescription = if (label.isEmpty()) "" else ui("输入 $label", "Type $label")
                    key.visibility = if (label.isEmpty()) INVISIBLE else VISIBLE
                    key.isEnabled = label.isNotEmpty() && isEnabled && !blocked
                }
                symbolPageLabel?.let { indicator ->
                    indicator.text = pageIndicatorText()
                    indicator.contentDescription = pageIndicatorDescription()
                }
            }
        }
    }

    private var stripCode = ""
    private fun updatePreedit() {
        strokePreview.text = preeditText
        strokePreview.visibility = if (preeditText.isEmpty()) GONE else VISIBLE
        clearPreedit.visibility = if (preeditText.isEmpty()) INVISIBLE else VISIBLE
    }

    private fun refreshStrip() {
        stripCode = preeditText.toString()
        strip.composing = stripCode.isNotEmpty()
        strip.submit(
            lastCandidates.map { ImeCandidateStrip.Item(it.label, it.select) },
            if (preeditText.isEmpty()) null else preeditText,
        )
    }

    private fun refreshBlockedVisuals() {
        val interactive = isEnabled && !blocked
        keys.forEach { key ->
            key.isEnabled = interactive && key.text.isNotEmpty()
            key.alpha = if (interactive) 1f else 0.45f
        }
        clearPreedit.isEnabled = interactive
        clearPreedit.alpha = if (interactive) 1f else 0.45f
        strip.setBlocked(!interactive)
    }

    private fun setExpandedOverlay(expanded: Boolean) {
        body.importantForAccessibility = if (expanded) {
            IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else {
            IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
        if (expanded) {
            val overlay = strip.expandedView
            if (expandedOverlay !== overlay) {
                expandedOverlay?.let { bodyHost.removeView(it) }
                overlay.layoutParams = FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT)
                bodyHost.addView(overlay)
                expandedOverlay = overlay
            } else {
                overlay.bringToFront()
            }
        } else if (expandedOverlay != null) {
            expandedOverlay?.let { bodyHost.removeView(it) }
            expandedOverlay = null
        }
    }

    private fun closeExpandedOverlay() {
        if (expandedOverlay != null) setExpandedOverlay(false)
        strip.closeExpanded()
    }

    private fun commandKey(
        label: String,
        description: String,
        command: String,
        repeat: Boolean = false,
        labelSize: Float = 16f,
        accent: Boolean = false,
    ): ImeActionButton = keyButton(
        label = label,
        description = description,
        onAction = { onCommand(command) },
        repeat = repeat,
        labelSize = labelSize,
        accent = accent,
    )

    private fun textKey(label: String, description: String, text: String, labelSize: Float = 16f): ImeActionButton =
        keyButton(
            label = label,
            description = description,
            onAction = { onText(text) },
            labelSize = labelSize,
        )

    private fun spaceButton(): ImeActionButton {
        val space = keyButton(
            label = ui("空格", "space"),
            description = ui("空格，上滑输入0，长按说话", "Space, swipe up for 0, hold to speak"),
            onAction = { onCommand("space") },
            onHold = { onCommand("voice_hold") },
            onSwipeUp = { onText("0") },
            holdDelay = spaceVoiceHoldMs(context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)),
            labelSize = 15f,
        )
        space.micIcon = true
        space.topHint = "0"
        space.trayIcon = true
        space.background = keyBackground(palette.key)
        space.tag = "ime-stroke-space"
        return space
    }

    private fun keyBackground(normal: Int): StateListDrawable = StateListDrawable().apply {
        addState(intArrayOf(android.R.attr.state_pressed), rounded(palette.pressed, dp(9)))
        addState(intArrayOf(), rounded(normal, dp(9)))
    }

    private fun keyButton(
        label: String,
        description: String,
        onAction: () -> Unit,
        onHold: (() -> Unit)? = null,
        repeat: Boolean = false,
        holdDelay: Long = 500L,
        labelSize: Float = 16f,
        onSwipeUp: (() -> Unit)? = null,
        accent: Boolean = false,
    ): ImeActionButton {
        val button = ImeActionButton(
            context,
            palette,
            label,
            description = description,
            accent = accent,
            onAction = onAction,
            onHold = onHold,
            repeatOnHold = repeat,
            onSwipeUp = onSwipeUp,
            holdDelayMs = holdDelay,
            onFeedback = onFeedback,
            interactionPolicy = policy,
        )
        val mainLabel = label.substringAfter('\n', label)
        val stroke = mainLabel in setOf("一", "丨", "丿", "丶", "乛", "通配")
        val isWhite = stroke || mainLabel in fixedMarks || mainLabel == ui("空格", "space")
        button.textSize = if (stroke) {
            if (mainLabel.length > 1) 20f else 26f
        } else labelSize
        button.background = keyBackground(
            when {
                accent -> palette.accent
                isWhite -> palette.key
                else -> palette.auxiliary
            },
        )
        if ('\n' in label) {
            button.maxLines = 2
            button.text = SpannableString(label).apply {
                setSpan(RelativeSizeSpan(0.5f), 0, label.indexOf('\n'), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        button.setTextColor(if (accent) Color.WHITE else palette.text)
        keys.add(button)
        return button
    }

    private fun symbolItems(): List<String> = symbols

    private fun pageIndicatorText(): String = "${(symbolPage + 1).coerceAtMost(symbolPageCount)}/$symbolPageCount"

    private fun pageIndicatorDescription(): String =
        ui("第 ${symbolPage + 1} 页，共 $symbolPageCount 页", "Page ${symbolPage + 1} of $symbolPageCount")

    private fun rounded(color: Int, radius: Int): GradientDrawable = GradientDrawable().apply {
        setColor(color)
        cornerRadius = radius.toFloat()
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private fun ui(zh: String, en: String): String = if (englishUi) en else zh

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        refreshBlockedVisuals()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (visibility != VISIBLE && childCount > 0) cancelInteractions()
    }
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (w != oldw || h != oldh) cancelInteractions()
    }
    override fun onDetachedFromWindow() {
        cancelInteractions()
        super.onDetachedFromWindow()
    }
}
