package com.openless.app

import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.text.SpannableString
import android.text.Spanned
import android.text.style.RelativeSizeSpan
import android.view.Gravity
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
    private val keyboardSwipe by lazy { ImeKeyboardSwipePicker(bodyHost, palette,
        { !blocked && isShown }, { onKeyboardChoice("english") }, onKeyboardChoice, onFeedback) }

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
        keyboardSwipe.cancel()
        keys.forEach { it.cancelInteraction() }
        clearPreedit.cancelInteraction()
        strip.cancelInteractions()
    }

    fun setBlocked(blocked: Boolean) {
        this.blocked = blocked
        if (blocked) {
            keyboardSwipe.cancel()
            closeExpandedOverlay()
            keys.forEach { it.cancelInteraction() }
            clearPreedit.cancelInteraction()
        }
        refreshBlockedVisuals()
        if (!blocked) updateDynamicContent()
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
        val row = LinearLayout(context).apply { gravity = Gravity.CENTER }
        row.addView(buildPunctuationRail(), LayoutParams(0, LayoutParams.MATCH_PARENT, 0.135f))
        row.addView(buildStrokeGrid(), LayoutParams(0, LayoutParams.MATCH_PARENT, 0.69f))
        row.addView(buildStrokeActions(), LayoutParams(0, LayoutParams.MATCH_PARENT, 0.175f))
        body.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, 0, 3f))
        val bottom = LinearLayout(context)
        val language = commandKey("中/EN", ui("切换中英文", "Switch language"), "language", labelSize = 14f).apply {
            tag = "ime-stroke-language"
            keyboardSwipe.bind(this)
        }
        val space = spaceButton()
        listOf(commandKey("符号", ui("符号", "Symbols"), "symbols"), space, language,
            commandKey("回车", ui("回车", "Enter"), "enter")).forEach { key ->
            bottom.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, if (key === space) 2.4f else 1f).apply {
                setMargins(dp(2), dp(2), dp(2), dp(2))
            })
        }
        body.addView(bottom, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
    }

    private fun buildPunctuationRail(): LinearLayout {
        val rail = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(1), dp(1), dp(1), dp(1))
            background = rounded(palette.auxiliary, dp(6))
        }
        rail.tag = "ime-stroke-punctuation"
        fixedMarks.forEach { mark ->
            keyButton(
                label = mark,
                description = ui("标点 $mark", "Punctuation $mark"),
                onAction = { onText(mark) },
                labelSize = 17f,
            ).also { key ->
                rail.addView(key, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            }
        }
        return rail
    }

    private fun buildStrokeGrid(): LinearLayout {
        val grid = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
        }
        val rows = listOf(
            listOf(
                commandKey("一", ui("横", "Horizontal stroke"), "h"),
                commandKey("丨", ui("竖", "Vertical stroke"), "s"),
                commandKey("丿", ui("撇", "Left falling stroke"), "p"),
            ),
            listOf(
                commandKey("丶", ui("点", "Dot stroke"), "n"),
                commandKey("乙", ui("折", "Turning stroke"), "z"),
                commandKey("通配\n？", ui("通配符", "Wildcard"), "*"),
            ),
            listOf(
                commandKey("123", ui("数字与符号", "Numbers and symbols"), "numbers"),
                commandKey("分词", ui("分词", "Segment word"), "segment"),
                commandKey("语音", ui("语音输入", "Voice input"), "voice"),
            ),
        )
        rows.forEach { rowKeys ->
            val row = LinearLayout(context).apply { gravity = Gravity.CENTER }
            rowKeys.forEach { key ->
                row.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                    setMargins(dp(2), dp(2), dp(2), dp(2))
                })
            }
            grid.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        }
        return grid
    }

    private fun buildStrokeActions(): LinearLayout {
        val actions = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
        }
        val cells = listOf(
            commandKey("⌫", ui("退格", "Backspace"), "backspace", labelSize = 22f),
            commandKey("重输", ui("清除笔画编码", "Clear stroke code"), "clear", labelSize = 15f),
            commandKey("↵", ui("回车", "Enter"), "enter", labelSize = 22f),
        )
        cells.forEach { key ->
            actions.addView(key, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f).apply {
                setMargins(dp(1), dp(1), dp(1), dp(1))
            })
        }
        return actions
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
    ): ImeActionButton = keyButton(
        label = label,
        description = description,
        onAction = { onCommand(command) },
        repeat = repeat,
        labelSize = labelSize,
    )

    private fun textKey(label: String, description: String, text: String, labelSize: Float = 16f): ImeActionButton =
        keyButton(
            label = label,
            description = description,
            onAction = { onText(text) },
            labelSize = labelSize,
        )

    private fun spaceButton(): ImeActionButton = keyButton(
        label = ui("空格", "space"),
        description = ui("空格，长按说话", "Space, hold to speak"),
        onAction = { onCommand("space") },
        onHold = { onCommand("voice_hold") },
        holdDelay = spaceVoiceHoldMs(context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)),
        labelSize = 15f,
    )

    private fun keyButton(
        label: String,
        description: String,
        onAction: () -> Unit,
        onHold: (() -> Unit)? = null,
        repeat: Boolean = false,
        holdDelay: Long = 500L,
        labelSize: Float = 16f,
    ): ImeActionButton {
        val button = ImeActionButton(
            context,
            palette,
            label,
            description = description,
            onAction = onAction,
            onHold = onHold,
            repeatOnHold = repeat,
            holdDelayMs = holdDelay,
            onFeedback = onFeedback,
            interactionPolicy = policy,
        )
        val stroke = label in listOf("一", "丨", "丿", "丶", "乙", "通配\n？")
        button.textSize = if (stroke) 26f else labelSize
        button.background = android.graphics.drawable.StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), rounded(palette.pressed, dp(9)))
            addState(intArrayOf(), rounded(if (stroke || label == ui("空格", "space")) palette.key else palette.auxiliary, dp(9)))
        }
        if ('\n' in label) {
            button.maxLines = 2
            button.text = SpannableString(label).apply {
                setSpan(RelativeSizeSpan(0.5f), 0, label.indexOf('\n'), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        button.setTextColor(palette.text)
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
