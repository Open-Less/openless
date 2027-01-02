package com.openless.app

import android.animation.ArgbEvaluator
import android.animation.ValueAnimator
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.animation.PathInterpolator
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

internal class ImeClipboardPanel(
    context: Context,
    private val palette: ImePalette,
    header: View,
    private val englishUi: Boolean,
    private val onPaste: (String) -> Unit,
    private val onPolish: (String, Boolean, () -> Boolean) -> Unit,
    private val onFeedback: () -> Unit = {},
    private val polishBusy: () -> Boolean = { false },
    private val cancelPolish: (ImeClipboardPanel) -> Unit = {},
    private val editPhrase: (String?) -> Unit = {},
    private val pastePhrase: (String) -> Unit = onPaste,
) : LinearLayout(context) {
    private val content = FrameLayout(context)
    private val rows = LinearLayout(context).apply { orientation = VERTICAL }
    private val history = ScrollView(context).apply {
        tag = "ime-clipboard-list"
        isVerticalScrollBarEnabled = false
        addView(rows, FrameLayout.LayoutParams(-1, -2))
    }
    private var generation = 0L
    private var actionGeneration = 0L
    private var editorToken: Long? = null
    private var blocked = false
    private var overlay: View? = null
    private var previousFocus: View? = null

    private val phrases = ImeQuickPhrases(context)
    private var clips = emptyList<String>()
    private var showingPhrases = false
    private var opened: ImeSwipeCard? = null
    private val clipTab = tab(ui("剪贴板", "Clipboard"), "ime-tab-clips") { switch(false) }
    private val phraseTab = tab(ui("常用语", "Phrases"), "ime-tab-phrases") { switch(true) }
    private val addPhrase = button("＋", "ime-phrase-add") { if (showingPhrases) editPhrase(null) }.apply {
        contentDescription = ui("新增常用语", "Add phrase")
    }

    // One capsule wraps both options; the selected pill slides inside it so the
    // switch never looks like two loose labels and never reaches the close icon.
    private val tabPill = FrameLayout(context)
    private val tabIndicator = View(context)
    private val tabRow = LinearLayout(context)
    private var tabColumn = 0
    private var tabProgress = 0f
    private var tabAnimator: ValueAnimator? = null

    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        val bar = FrameLayout(context)
        bar.addView(header, FrameLayout.LayoutParams(-1, -1))
        // The clipboard panel owns this whole 54dp strip with its tab capsule and
        // phrase "+" button. Keep the shared toolbar's left back control visible
        // (tapping it returns to the main keyboard) and hide only its shortcut
        // slots and right-hand collapse/close control, which otherwise peeks out
        // at the top-right and collides with the phrase "+".
        tabPill.background = capsule(dp(17), palette.key)
        tabPill.setPadding(dp(3), dp(3), dp(3), dp(3))
        tabPill.tag = "ime-clip-tab-pill"
        tabIndicator.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        tabIndicator.background = capsule(dp(14), palette.accent and 0x33FFFFFF)
        tabPill.addView(tabIndicator, FrameLayout.LayoutParams(0, -1))
        tabRow.orientation = HORIZONTAL
        tabRow.isBaselineAligned = false
        tabRow.addView(clipTab, LayoutParams(0, -1, 1f))
        tabRow.addView(phraseTab, LayoutParams(0, -1, 1f))
        tabRow.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft) syncTabIndicator()
        }
        tabPill.addView(tabRow, FrameLayout.LayoutParams(-1, -1))
        bar.addView(tabPill, FrameLayout.LayoutParams(-1, dp(34), Gravity.CENTER).apply {
            // Keep the capsule clear of both ends of the 54dp strip (shared
            // header padding stays reserved even though its chrome is hidden).
            setMargins(dp(60), 0, dp(60), 0)
        })
        bar.addView(addPhrase, FrameLayout.LayoutParams(dp(36), dp(34), Gravity.END or Gravity.CENTER_VERTICAL).apply {
            setMargins(0, 0, dp(14), 0)
        })
        // Same 54dp strip as the typing toolbar so the header never resizes.
        addView(bar, LayoutParams(-1, dp(54)))
        content.addView(history, FrameLayout.LayoutParams(-1, -1))
        addView(content, LayoutParams(-1, 0, 1f))
    }

    fun showPhrases() = switch(true)

    fun clearPrivateContent(token: Long) {
        showingPhrases = false
        setBlocked(true)
        render(token, emptyList(), reset = true)
    }

    private fun switch(phrases: Boolean) {
        if (blocked) return
        showingPhrases = phrases
        render(editorToken ?: return, clips, reset = true, animateTabs = true)
    }

    fun render(token: Long, entries: List<String>, reset: Boolean = false, animateTabs: Boolean = false) {
        if (token != editorToken) showingPhrases = false
        clips = entries
        val oldScroll = if (!reset && token == editorToken) history.scrollY else 0
        syncTabs(animateTabs)
        addPhrase.visibility = if (showingPhrases) VISIBLE else GONE
        cancelInteractions()
        editorToken = token
        val rendered = generation
        rows.removeAllViews()
        val phraseSnapshot = if (showingPhrases) phrases.snapshot() else null
        val saved = phrases.entries(phraseSnapshot)
        fun currentCard(): Boolean {
            if (!rowCurrent(rendered)) return false
            if (!showingPhrases || phraseSnapshot == phrases.snapshot()) return true
            // A different panel edited the list. Never redirect a stale tap to the new row.
            render(token, clips)
            return false
        }
        val texts = if (showingPhrases) saved.map { it.text } else entries
        val empty = if (showingPhrases) ui("暂无常用语，点 ＋ 新增", "Tap + to add a phrase") else ui("暂无剪贴板记录", "No clipboard history")
        if (texts.isEmpty()) rows.addView(label(empty).apply {
            gravity = Gravity.CENTER
            setTextColor(palette.secondaryText)
        }, LayoutParams(-1, dp(48)))
        texts.forEachIndexed { index, text ->
            val entry = saved.getOrNull(index)
            val id = if (entry == null) "ime-clip" else "ime-phrase"
            // Preview text keeps its line breaks (at most three lines, see
            // ImeGraphemeText.clipboardPreview) and is cut only on grapheme
            // boundaries: splitting a surrogate pair / ZWJ emoji rendered as
            // garbage while the inserted text (always [text]) stayed correct.
            // EmojiCompat spans are applied after the cut and preserved
            // through the width-fit transformation.
            val shown = previewText(text)
            val preview = ImeEmojiText.safe(if (entry?.pinned == true) "↑  $shown" else shown)
            // Full [text] (newlines preserved) is what onPaste commits below;
            // only this preview is limited to three lines.
            val card = previewButton(preview, "$id-item-$index") {
                if (currentCard()) {
                    ++actionGeneration
                    if (entry == null) onPaste(text) else pastePhrase(text)
                }
            }.apply {
                gravity = Gravity.START or Gravity.CENTER_VERTICAL
                maxLines = PREVIEW_LINES
                // ImeGraphemePreviewView owns grapheme-safe width fitting; native
                // ellipsizing could cut a cluster the transformation already kept.
                ellipsize = null
                minimumHeight = dp(48)
                setPadding(dp(12), dp(6), dp(12), dp(6))
                if (entry == null) setOnLongClickListener {
                    if (!rowCurrent(rendered) || polishBusy()) false else {
                        showPolishMenu(text, rendered)
                        true
                    }
                }
            }
            val actions = LinearLayout(context).apply {
                orientation = HORIZONTAL
                isBaselineAligned = false
                setPadding(dp(2), 0, dp(2), 0)
            }
            fun action(name: String, title: String, run: () -> Unit) {
                val click = {
                    if (actions.isShown && currentCard()) {
                        opened?.close()
                        run()
                    }
                }
                if (entry == null) {
                    val icon = object : View(context) {
                        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                            color = if (name == "delete") palette.error else palette.text
                        }
                        override fun onDraw(canvas: Canvas) {
                            ImeIcons.tool(canvas, paint, name, width / 2f, height / 2f, dp(22).toFloat())
                        }
                    }.apply {
                        tag = "$id-$name-$index"
                        contentDescription = title
                        isFocusable = true
                        background = RippleDrawable(ColorStateList.valueOf(palette.pressed), null, capsule(dp(10), -1))
                        setOnClickListener {
                            if (!blocked) {
                                onFeedback()
                                click()
                            }
                        }
                    }
                    actions.addView(icon, LayoutParams(0, -1, 1f))
                    return
                }
                actions.addView(button(title, "$id-$name-$index", click).apply {
                    textSize = 13f
                    gravity = Gravity.CENTER
                    includeFontPadding = false
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    setPadding(dp(4), 0, dp(4), 0)
                    // Each action is its own rounded card so the three options read
                    // as separated buttons instead of one overlapping text run.
                    background = RippleDrawable(ColorStateList.valueOf(palette.pressed), capsule(dp(12), palette.key), null)
                    if (name == "delete") setTextColor(palette.error)
                }, LayoutParams(0, -1, 1f).apply { marginStart = dp(3); marginEnd = dp(3) })
            }
            if (entry == null) {
                actions.background = capsule(dp(10), ArgbEvaluator().evaluate(.16f, palette.key, palette.text) as Int)
                action("delete", ui("删除", "Delete")) {
                    OpenLessClipboardHistory.delete(context, text)
                    render(token, clips.filterNot { it == text })
                }
                action("polish", ui("润色", "Polish")) { if (!polishBusy()) showPolishMenu(text, rendered) }
                action("save", ui("保存为常用语", "Save phrase")) {
                    if (phrases.save(text)) {
                        switch(true)
                        android.widget.Toast.makeText(context, ui("已保存为常用语", "Phrase saved"), android.widget.Toast.LENGTH_SHORT).show()
                    }
                }
            } else {
                action("pin", if (entry.pinned) ui("取消置顶", "Unpin") else ui("置顶", "Pin")) {
                    phrases.toggle(text)
                    switch(true)
                }
                action("edit", ui("编辑", "Edit")) { editPhrase(text) }
                action("delete", ui("删除", "Delete")) {
                    phrases.delete(text)
                    render(token, clips)
                }
            }
            val row = ImeSwipeCard(card, actions, compact = entry == null) {
                if (opened !== it) opened?.close()
                opened = it
            }
            rows.addView(row, LayoutParams(-1, -2).apply { setMargins(dp(12), dp(2), dp(12), dp(2)) })
        }
        updateRows()
        history.post { if (rendered == generation) history.scrollTo(0, oldScroll) }
    }

    /** Display-only shortening; never used for the value handed to the editor. */
    private fun previewText(text: String) = ImeGraphemeText.clipboardPreview(text, PREVIEW_LINES, PREVIEW_GRAPHEMES)

    private fun rowCurrent(rendered: Long) = rendered == generation && isShown && !blocked && overlay == null

    private fun syncTabs(animate: Boolean) {
        clipTab.isSelected = !showingPhrases
        phraseTab.isSelected = showingPhrases
        clipTab.paint.isFakeBoldText = !showingPhrases
        phraseTab.paint.isFakeBoldText = showingPhrases
        val target = if (showingPhrases) 1f else 0f
        tabAnimator?.cancel()
        tabAnimator = null
        if (!animate || !isAttachedToWindow || tabProgress == target || !ValueAnimator.areAnimatorsEnabled()) {
            applyTabProgress(target)
            return
        }
        tabAnimator = ValueAnimator.ofFloat(tabProgress, target).apply {
            duration = 180L
            interpolator = PathInterpolator(.22f, 0f, 0f, 1f)
            addUpdateListener { applyTabProgress(it.animatedValue as Float) }
            start()
        }
    }

    private fun applyTabProgress(progress: Float) {
        tabProgress = progress
        tabIndicator.translationX = tabColumn * progress
        val evaluator = ArgbEvaluator()
        clipTab.setTextColor(evaluator.evaluate(1f - progress, palette.secondaryText, palette.accent) as Int)
        phraseTab.setTextColor(evaluator.evaluate(progress, palette.secondaryText, palette.accent) as Int)
        clipTab.alpha = .72f + .28f * (1f - progress)
        phraseTab.alpha = .72f + .28f * progress
    }

    /** Waits for real widths so the sliding pill lands exactly on one half. */
    private fun syncTabIndicator() {
        val column = (tabRow.width / 2f).toInt()
        if (column <= 0) return
        tabColumn = column
        val params = tabIndicator.layoutParams as FrameLayout.LayoutParams
        if (params.width != column) {
            params.width = column
            tabIndicator.layoutParams = params
        }
        applyTabProgress(tabProgress)
    }

    private fun showPolishMenu(text: String, rendered: Long) {
        val action = ++actionGeneration
        val menu = LinearLayout(context).apply {
            orientation = VERTICAL
            setPadding(dp(6), 0, dp(6), dp(4))
        }
        val sheet = ScrollView(context).apply {
            tag = "ime-clipboard-polish-menu"
            addView(menu, FrameLayout.LayoutParams(-1, -2))
        }
        fun addChoice(title: String, id: String, chooseStyle: Boolean) {
            menu.addView(button(title, id) {
                if (overlay === sheet && action == actionGeneration && !blocked) {
                    dismissOverlay()
                    onPolish(text, chooseStyle) { rowCurrent(rendered) && action == actionGeneration }
                }
            }, LayoutParams(-1, dp(48)))
        }
        val caption = label(ui("润色会将此条文字发送至已配置的 AI 服务", "Polish sends this entry to your configured AI provider")).apply {
            textSize = 12f
            setTextColor(palette.secondaryText)
            gravity = Gravity.CENTER
        }
        menu.addView(caption, LayoutParams(-1, -2))
        addChoice(ui("使用默认风格包润色", "Polish with default style"), "ime-clipboard-polish-default", false)
        addChoice(ui("选择风格包润色", "Choose a style to polish"), "ime-clipboard-polish-choose", true)
        menu.addView(button(ui("取消", "Cancel"), "ime-clipboard-polish-cancel") { dismissPreview() }, LayoutParams(-1, dp(44)))
        // Keep the short menu reachable even at small/floating keyboard heights.
        showOverlay(sheet)
        menu.getChildAt(1).requestFocus()
    }

    fun showPreview(text: String, confirm: () -> Unit) {
        dismissOverlay()
        val rendered = generation
        val sheet = LinearLayout(context).apply {
            orientation = VERTICAL
            tag = "ime-clipboard-preview"
        }
        val fullText = label(ImeEmojiText.safe(text)).apply {
            tag = "ime-clipboard-preview-text"
            setPadding(dp(12), dp(8), dp(12), dp(8))
            isFocusable = true
        }
        sheet.addView(ScrollView(context).apply {
            addView(fullText, FrameLayout.LayoutParams(-1, -2))
        }, LayoutParams(-1, 0, 1f))
        sheet.addView(LinearLayout(context).apply {
            addView(button(ui("取消", "Cancel"), "ime-clipboard-preview-cancel") { dismissPreview() }, LayoutParams(0, dp(48), 1f))
            addView(button(ui("上屏", "Insert"), "ime-clipboard-preview-confirm") {
                if (rendered == generation && this@ImeClipboardPanel.overlay === sheet && this@ImeClipboardPanel.isShown && !blocked) {
                    dismissOverlay()
                    ++actionGeneration
                    confirm()
                }
            }, LayoutParams(0, dp(48), 1f))
        })
        showOverlay(sheet)
        fullText.requestFocus()
    }

    private fun showOverlay(view: View) {
        previousFocus = findFocus()
        overlay = view
        view.setBackgroundColor(palette.surface)
        history.visibility = INVISIBLE
        content.addView(view, FrameLayout.LayoutParams(-1, -1))
    }

    private fun dismissOverlay(): Boolean {
        val old = overlay ?: return false
        overlay = null
        content.removeView(old)
        history.visibility = VISIBLE
        previousFocus?.takeIf { it.isShown }?.requestFocus()
        previousFocus = null
        return true
    }

    fun dismissPreview(): Boolean {
        val dismissed = dismissOverlay()
        if (!dismissed && !polishBusy()) return false
        cancelPolish(this)
        ++actionGeneration
        return true
    }

    fun setBlocked(value: Boolean) {
        if (value && !blocked) {
            cancelPolish(this)
            ++actionGeneration
            dismissOverlay()
            opened?.close()
        }
        blocked = value
        updateRows()
    }

    private fun updateRows() {
        for (i in 0 until rows.childCount) rows.getChildAt(i).apply {
            if (blocked) cancelPendingInputEvents()
            isEnabled = !blocked
            alpha = if (blocked) .45f else 1f
        }
    }

    fun cancelInteractions() {
        cancelPolish(this)
        ++generation
        ++actionGeneration
        dismissOverlay()
        opened?.close()
        opened = null
        rows.cancelPendingInputEvents()
    }

    override fun onDetachedFromWindow() {
        tabAnimator?.cancel()
        tabAnimator = null
        cancelInteractions()
        super.onDetachedFromWindow()
    }

    private fun capsule(radius: Int, color: Int) = GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        cornerRadius = radius.toFloat()
        setColor(color)
    }

    /** Tab labels sit inside the shared capsule and own no opaque background. */
    private fun tab(value: String, id: String, action: () -> Unit) = label(value).apply {
        tag = id
        isFocusable = true
        gravity = Gravity.CENTER
        includeFontPadding = false
        textSize = 14f
        background = null
        setOnClickListener {
            if (!blocked) {
                onFeedback()
                action()
            }
        }
    }

    private fun label(value: CharSequence, preview: Boolean = false): TextView =
        (if (preview) ImeGraphemePreviewView(context) else TextView(context)).apply {
            text = value
            textSize = 15f
            // Explicit default sans family so an OEM/theme font override without
            // a colour-emoji fallback cannot shadow the platform fallback chain.
            typeface = Typeface.DEFAULT
            setTextColor(palette.text)
            gravity = Gravity.CENTER
        }

    private fun button(value: String, id: String, action: () -> Unit) =
        applyButton(label(value), id, action)

    private fun previewButton(value: CharSequence, id: String, action: () -> Unit) =
        applyButton(label(value, preview = true), id, action)

    private fun applyButton(view: TextView, id: String, action: () -> Unit) = view.apply {
        tag = id
        isFocusable = true
        background = RippleDrawable(ColorStateList.valueOf(palette.pressed), GradientDrawable().apply {
            cornerRadius = dp(8).toFloat()
            setColor(palette.key)
        }, null)
        setOnClickListener {
            if (!blocked) {
                onFeedback()
                action()
            }
        }
    }

    private fun ui(zh: String, en: String) = if (englishUi) en else zh
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()

    private companion object {
        /** Three-line list preview; every cluster stays whole at the cut. */
        const val PREVIEW_LINES = 3
        const val PREVIEW_GRAPHEMES = 96
    }
}
