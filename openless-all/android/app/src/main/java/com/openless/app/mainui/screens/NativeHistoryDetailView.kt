package com.openless.app.mainui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import com.openless.app.mainui.components.*

/** Full-page reading surface. Only explicit gestures copy/share/play; deletion stays host-confirmed. */
class NativeHistoryDetailView(
    context: Context,
    onClose: () -> Unit,
    private val theme: MainUiTheme = MainUiTheme.from(context),
    private val onDelete: (() -> Unit)? = null
) : LinearLayout(context) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var disposed = false
    private var restoreY: Int? = null
    private var audio: NativeHistoryAudioView? = null
    private var shareAction: (() -> Unit)? = null
    private val content = MainUiViews.column(context, MainUiSpace.PAGE)
    val scroll = ScrollView(context).apply { isFillViewport = true; clipToPadding = false; addView(content) }
    val closeButton = MainUiViews.action(context, "‹", theme, false) { if (!disposed) onClose() }.apply {
        contentDescription = t("返回历史记录", "Back to history")
        background = dockGlass(context, theme); textSize = 28f; setPadding(0, 0, 0, 0)
    }
    private val share = NativeGlyphButton(context, SettingsGlyph.SHARE, t("分享文本", "Share text"), theme) {
        if (!disposed) shareAction?.invoke()
    }.apply { isEnabled = false }
    init {
        orientation = VERTICAL
        setBackgroundColor(theme.canvas)
        val header = LinearLayout(context).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dp(16), context.dp(8), context.dp(16), context.dp(8))
            addView(closeButton, LayoutParams(context.dp(48), context.dp(48)))
            addView(MainUiViews.text(context, t("记录详情", "Record details"), 17f, theme.text, true).apply {
                gravity = Gravity.CENTER
                if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
            }, LayoutParams(0, -2, 1f).apply { marginStart = context.dp(8); marginEnd = context.dp(8) })
            addView(share, LayoutParams(context.dp(48), context.dp(48)))
        }
        addView(header, LayoutParams(-1, -2))
        addView(scroll, LayoutParams(-1, 0, 1f))
        scroll.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyScrollRestore() }
        content.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyScrollRestore() }
        scroll.setOnTouchListener { _, event ->
            if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN) restoreY = null
            false
        }
    }
    fun pausePlayback() { audio?.pause() }
    fun dispose() {
        disposed = true; audio?.close(); audio = null; shareAction = null
        share.isEnabled = false; closeButton.isEnabled = false
    }
    fun setBottomClearance(px: Int) { scroll.setPadding(0, 0, 0, px.coerceAtLeast(0)) }
    val scrollPosition: Int get() = restoreY ?: scroll.scrollY
    fun restoreScroll(y: Int) { restoreY = y.coerceAtLeast(0); applyScrollRestore() }
    private fun applyScrollRestore() {
        val y = restoreY ?: return
        scroll.post {
            if (!disposed && restoreY == y && !scroll.isLayoutRequested && !content.isLayoutRequested && scroll.height > 0) {
                scroll.scrollTo(0, y); restoreY = null
            }
        }
    }
    private fun reset(): Boolean {
        if (disposed) return false
        audio?.close(); audio = null; shareAction = null; share.isEnabled = false
        content.removeAllViews(); return true
    }
    private fun card(): LinearLayout = MainUiViews.card(context, theme, 20).also {
        content.addView(it, LayoutParams(-1, -2).apply { bottomMargin = context.dp(16) })
    }
    private fun label(parent: LinearLayout, value: String, size: Float = 13f, color: Int = theme.secondaryText, strong: Boolean = false) =
        MainUiViews.text(context, value, size, color, strong).also { parent.addView(it, LayoutParams(-1, -2)) }
    private fun state(title: String, message: String) {
        if (!reset()) return
        val panel = card()
        label(panel, title, 22f, theme.text, true)
        label(panel, message, 15f).apply { setPadding(0, context.dp(10), 0, 0) }
    }
    fun showLoading() = state(t("正在读取记录…", "Loading record…"), t("稍候即可查看完整文字。", "Your full transcript will appear shortly."))
    fun showUnavailable() = state(t("记录不可用", "Record unavailable"),
        t("此记录已不可用，可能已被删除或按保留策略移除。", "This record is no longer available. It may have been deleted or removed by retention."))
    fun showFailure(onRetry: () -> Unit) {
        state(t("无法读取记录", "Could not load record"), t("无法读取记录，请重试。", "Could not load this record. Please retry."))
        if (!disposed) content.addView(MainUiViews.action(context, t("重试", "Retry"), theme, false) { if (!disposed) onRetry() }, LayoutParams(-1, -2))
    }
    private fun copyText(value: String) {
        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText("OpenLess", value))
        NativeToast.show(context, t("已复制", "Copied"), theme)
    }
    private fun transcript(title: String, value: String, copyLabel: String, primary: Boolean = false) {
        val panel = card()
        label(panel, title, 17f, theme.text, true).apply {
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }
        label(panel, value.ifEmpty { t("暂无文字", "No text") }, if (primary) 19f else 16f,
            if (value.isEmpty()) theme.secondaryText else theme.text).apply {
            setPadding(0, context.dp(14), 0, context.dp(16))
            setLineSpacing(context.dp(5f), 1f); setTextIsSelectable(value.isNotEmpty())
            // Long URLs and unbroken provider text must wrap, never force horizontal scrolling.
            setHorizontallyScrolling(false)
        }
        panel.addView(MainUiViews.action(context, copyLabel, theme, primary) { if (!disposed) copyText(value) }.apply {
            isEnabled = value.isNotEmpty()
        }, LayoutParams(-1, -2))
    }
    fun bind(record: NativeHistoryRecord) {
        if (!reset()) return
        val formatting = NativeHistoryFormatting()
        val date = formatting.date(record.createdAt) ?: t("时间未知", "Time unknown")
        val result = record.finalText.ifBlank { record.raw }
        val original = record.original
        val summary = card()
        label(summary, t("语音记录", "Voice entry"), 13f)
        label(summary, date, 20f, theme.text, true).apply { setPadding(0, context.dp(6), 0, context.dp(10)) }
        val metrics = listOfNotNull(record.durationMs?.let { formatting.duration(it, copy) },
            t("${result.codePointCount(0, result.length)} 字", "${result.codePointCount(0, result.length)} characters"))
        label(summary, metrics.joinToString(" · "))
        record.errorCode?.let { label(summary, formatting.error(it, copy), 14f, theme.danger).apply { setPadding(0, context.dp(10), 0, 0) } }
        if (record.hasAudio != false) {
            val audioCard = card()
            audio = NativeHistoryAudioView(context, record, theme).also { audioCard.addView(it, LayoutParams(-1, -2)) }
        }
        transcript(t("最终文本", "Final text"), result, t("复制结果", "Copy result"), primary = true)
        // Compare in a single reading column: never squeeze transcripts into side-by-side columns.
        transcript(t("原始转写", "Original transcript"), original, t("复制原文", "Copy original"))
        if (record.asrTranscript != null && record.raw != original && record.raw != result) {
            transcript(t("词典纠错后", "After vocabulary correction"), record.raw, t("复制纠错文本", "Copy corrected text"))
        }
        val actions = card()
        label(actions, t("记录操作", "Entry actions"), 17f, theme.text, true)
        val shareText = buildString {
            if (record.finalText.isNotBlank()) append(t("结果", "Result")).append("\n").append(record.finalText)
            if (original.isNotBlank()) {
                if (isNotEmpty()) append("\n\n")
                append(t("原文", "Original")).append("\n").append(original)
            }
        }
        shareAction = {
            val intent = Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"; putExtra(Intent.EXTRA_SUBJECT, "OpenLess $date"); putExtra(Intent.EXTRA_TEXT, shareText)
            }
            runCatching { context.startActivity(Intent.createChooser(intent, t("分享到…", "Share via…"))) }
                .onFailure { NativeToast.show(context, t("无法打开分享菜单", "Could not open sharing"), theme) }
        }
        share.isEnabled = shareText.isNotEmpty()
        actions.addView(MainUiViews.action(context, t("分享文本", "Share text"), theme, false) {
            if (!disposed) shareAction?.invoke()
        }.apply { isEnabled = shareText.isNotEmpty() }, LayoutParams(-1, -2).apply { topMargin = context.dp(12) })
        if (record.hasAudio == true) label(actions,
            t("此版本暂不支持历史录音重新转写。", "Re-transcription of saved recordings is not available in this version."), 13f).apply {
            setPadding(0, context.dp(12), 0, context.dp(4))
        }
        onDelete?.let { delete ->
            actions.addView(MainUiViews.action(context, t("删除记录", "Delete history entry"), theme, false) {
                if (!disposed) { pausePlayback(); delete() }
            }.apply { setTextColor(theme.danger) }, LayoutParams(-1, -2).apply { topMargin = context.dp(12) })
            label(actions, t("删除时也会移除该条记录保留的录音。", "Deleting also removes this entry’s saved recording."), 12f).apply { setPadding(0, context.dp(8), 0, 0) }
        }
        applyScrollRestore()
    }
}
