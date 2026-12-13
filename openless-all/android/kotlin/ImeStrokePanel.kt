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
    private var punctuation: List<String> = emptyList()
    private var blocked = false
    private var expandedOverlay: View? = null
    private var lastCandidates: List<Candidate> = emptyList()

    private val keys = mutableListOf<ImeActionButton>()
    private var punctuationKeys = emptyList<ImeActionButton>()
    private var symbolKeys = emptyList<ImeActionButton>()
    private var symbolPageLabel: TextView? = null

    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        setPadding(dp(4), dp(4), dp(4), dp(4))
        addView(header, LayoutParams(LayoutParams.MATCH_PARENT, dp(40)))

        val candidateRow = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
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
        val punctuationCapacityChanged =
            nextGeometry == Geometry.STROKE && punctuation.size != this.punctuation.size

        this.preeditText = preedit
        this.symbolPage = symbolPage
        this.symbolPageCount = symbolPageCount.coerceAtLeast(1)
        this.symbols = symbols
        this.punctuation = punctuation

        if (nextGeometry != geometry || punctuationCapacityChanged) {
            cancelInteractions()
            geometry = nextGeometry
            rebuildBody()
        } else {
            updateDynamicContent()
        }
        updatePreedit()
        refreshStrip()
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
        punctuationKeys = emptyList()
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
        body.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private fun buildPunctuationRail(): LinearLayout {
        val rail = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(1), dp(1), dp(1), dp(1))
            background = rounded(palette.auxiliary, dp(6))
        }
        rail.addView(
            commandKey("▲", ui("上一组标点", "Previous punctuation set"), "", labelSize = 12f, explicitAction = { onPunctuationPage(-1) }),
            LayoutParams(LayoutParams.MATCH_PARENT, dp(20)),
        )
        val marks = punctuationList()
        val buttons = marks.mapIndexed { index, mark ->
            keyButton(
                label = mark,
                description = ui("标点 $mark", "Punctuation $mark"),
                onAction = { punctuationList().getOrNull(index)?.let(onText) },
                labelSize = 17f,
            ).also { key ->
                rail.addView(key, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f).apply {
                    setMargins(dp(1), dp(1), dp(1), dp(1))
                })
            }
        }
        punctuationKeys = buttons
        rail.addView(
            commandKey("▼", ui("下一组标点", "Next punctuation set"), "", labelSize = 12f, explicitAction = { onPunctuationPage(1) }),
            LayoutParams(LayoutParams.MATCH_PARENT, dp(20)),
        )
        return rail
    }

    private fun buildStrokeGrid(): LinearLayout {
        val grid = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
        }
        val rows = listOf(
            listOf(
                commandKey("1\n一", ui("横", "Horizontal stroke"), "h", swipeDigit = "1"),
                commandKey("2\n丨", ui("竖", "Vertical stroke"), "s", swipeDigit = "2"),
                commandKey("3\n丿", ui("撇", "Left falling stroke"), "p", swipeDigit = "3"),
            ),
            listOf(
                commandKey("4\n丶", ui("点", "Dot stroke"), "n", swipeDigit = "4"),
                commandKey("5\n乙", ui("折", "Turning stroke"), "z", swipeDigit = "5"),
                commandKey("6\n？", ui("通配符", "Wildcard"), "*", swipeDigit = "6"),
            ),
            listOf(
                commandKey("7\n分词", ui("分词", "Segment word"), "segment", swipeDigit = "7"),
                textKey("8\n：", ui("冒号", "Colon"), ":", swipeDigit = "8"),
                commandKey("9\n语音", ui("语音输入", "Voice input"), "voice", swipeDigit = "9"),
            ),
            listOf(
                commandKey("中/EN", ui("切换中英文", "Switch language"), "language", labelSize = 14f).apply {
                    tag = "ime-stroke-language"; keyboardSwipe.bind(this)
                },
                spaceButton(),
                commandKey("符号", ui("符号", "Symbols"), "symbols", labelSize = 15f),
            ),
        )
        rows.forEachIndexed { index, rowKeys ->
            val row = LinearLayout(context).apply { gravity = Gravity.CENTER }
            rowKeys.forEach { key ->
                row.addView(key, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f).apply {
                    setMargins(dp(2), dp(2), dp(2), dp(2))
                })
            }
            grid.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, 0, if (index < 2) 1.22f else 1f))
        }
        return grid
    }

    private fun buildStrokeActions(): LinearLayout {
        val actions = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
        }
        val cells = listOf(
            commandKey("←", ui("退格", "Backspace"), "backspace", repeat = true, labelSize = 22f),
            commandKey("↵", ui("回车", "Enter"), "enter", labelSize = 22f),
            commandKey("清除", ui("清除笔画编码", "Clear stroke code"), "clear", labelSize = 15f),
            commandKey("123", ui("数字与符号", "Numbers and symbols"), "numbers", labelSize = 15f),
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
            Geometry.STROKE -> {
                val marks = punctuationList()
                punctuationKeys.forEachIndexed { index, key ->
                    val label = marks.getOrNull(index).orEmpty()
                    key.text = label
                    key.contentDescription = if (label.isEmpty()) "" else ui("标点 $label", "Punctuation $label")
                    key.visibility = if (label.isEmpty()) INVISIBLE else VISIBLE
                    key.isEnabled = label.isNotEmpty() && isEnabled && !blocked
                }
            }
            Geometry.NUMBER -> Unit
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

    private fun updatePreedit() {
        clearPreedit.visibility = if (preeditText.isEmpty()) INVISIBLE else VISIBLE
    }

    private fun refreshStrip() {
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
        swipeDigit: String? = null,
        repeat: Boolean = false,
        labelSize: Float = 16f,
        explicitAction: (() -> Unit)? = null,
    ): ImeActionButton = keyButton(
        label = label,
        description = description,
        onAction = explicitAction ?: { if (command.isNotEmpty()) onCommand(command) },
        onSwipeUp = swipeDigit?.let { digit -> { onText(digit) } },
        repeat = repeat,
        labelSize = labelSize,
    )

    private fun textKey(label: String, description: String, text: String, swipeDigit: String? = null, labelSize: Float = 16f): ImeActionButton =
        keyButton(
            label = label,
            description = description,
            onAction = { onText(text) },
            onSwipeUp = swipeDigit?.let { digit -> { onText(digit) } },
            labelSize = labelSize,
        )

    private fun spaceButton(): ImeActionButton = keyButton(
        label = ui("空格", "space"),
        description = ui("空格，长按说话", "Space, hold to speak"),
        onAction = { onCommand("space") },
        onSwipeUp = { onText("0") },
        onHold = { onCommand("voice_hold") },
        holdDelay = 900L,
        labelSize = 15f,
    )

    private fun keyButton(
        label: String,
        description: String,
        onAction: () -> Unit,
        onSwipeUp: (() -> Unit)? = null,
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
            onSwipeUp = onSwipeUp,
            holdDelayMs = holdDelay,
            onFeedback = onFeedback,
            interactionPolicy = policy,
        )
        val stroke = label.substringAfter('\n') in listOf("一", "丨", "丿", "丶", "乙", "？")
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

    private fun punctuationList(): List<String> =
        punctuation.ifEmpty { listOf(",", "°", "?", "!", "~") }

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
