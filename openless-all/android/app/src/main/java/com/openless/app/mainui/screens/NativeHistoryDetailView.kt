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

/** Read-only full-page history content. No fake audio controls, host writes or permission effects. */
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
    private val content = MainUiViews.column(context, MainUiSpace.PAGE)
    val scroll = ScrollView(context).apply { isFillViewport = true; clipToPadding = false; addView(content) }
    val closeButton = MainUiViews.action(context, "×", theme, false) { if (!disposed) onClose() }.apply {
        contentDescription = t("关闭详情", "Close details")
        minimumWidth = context.dp(48)
    }

    init {
        orientation = VERTICAL
        setBackgroundColor(theme.canvas)
        val header = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dp(16), context.dp(8), context.dp(16), context.dp(8))
            addView(MainUiViews.heading(context, t("记录详情", "Record details"), theme), LayoutParams(0, -2, 1f))
            addView(closeButton, LayoutParams(-2, -2).apply { marginStart = context.dp(8) })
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

    fun dispose() { disposed = true; closeButton.isEnabled = false }
    fun setBottomClearance(px: Int) { scroll.setPadding(0, 0, 0, px.coerceAtLeast(0)) }
    val scrollPosition: Int get() = restoreY ?: scroll.scrollY
    fun restoreScroll(y: Int) { restoreY = y.coerceAtLeast(0); applyScrollRestore() }
    private fun applyScrollRestore() {
        val y = restoreY ?: return
        scroll.post {
            if (!disposed && restoreY == y && !scroll.isLayoutRequested && !content.isLayoutRequested && scroll.height > 0) {
                scroll.scrollTo(0, y)
                restoreY = null
            }
        }
    }
    private fun text(value: String, heading: Boolean = false, color: Int = theme.text) {
        content.addView(MainUiViews.text(context, value, if (heading) 20f else 16f,
            color, heading).apply {
            if (heading && android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
            if (!heading) setTextIsSelectable(true)
        }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
    }
    fun showLoading() {
        content.removeAllViews()
        text(t("正在读取记录…", "Loading record…"))
    }
    fun showUnavailable() {
        content.removeAllViews()
        text(t("此记录已不可用，可能已被删除或按保留策略移除。", "This record is no longer available. It may have been deleted or removed by retention."))
    }
    fun showFailure(onRetry: () -> Unit) {
        content.removeAllViews()
        text(t("无法读取记录，请重试。", "Could not load this record. Please retry."))
        content.addView(MainUiViews.action(context, t("重试", "Retry"), theme, false) { if (!disposed) onRetry() })
    }
    fun bind(record: NativeHistoryRecord) {
        if (disposed) return
        content.removeAllViews()
        val formatting = NativeHistoryFormatting()
        val date = formatting.date(record.createdAt) ?: t("时间未知", "Time unknown")
        val original = record.original
        text(date)
        record.errorCode?.let { text(formatting.error(it, copy), color = theme.danger) }
        text(t("结果", "Result"), true)
        text(record.finalText)
        text(t("原文", "Original"), true)
        text(original)
        text(when (record.hasAudio) {
            true -> t("该记录含录音；播放、导出及重新处理端口仍在迁移。", "This record has audio; playback, export and reprocessing are still being ported.")
            false -> t("此记录没有录音。", "This record has no recording.")
            null -> t("录音状态尚未确认；未将旧记录判定为无录音。", "Recording availability is unknown for this record.")
        })
        fun action(label: String, enabled: Boolean, run: () -> Unit) {
            content.addView(MainUiViews.action(context, label, theme, false) { if (!disposed) run() }.apply {
                isEnabled = enabled
            }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        }
        fun copyText(label: String, value: String, message: String) {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            clipboard.setPrimaryClip(ClipData.newPlainText(label, value))
            NativeToast.show(context, message, theme)
        }
        val result = record.finalText.ifBlank { record.raw }
        action(t("复制结果", "Copy result"), result.isNotEmpty()) {
            copyText("OpenLess", result, t("已复制", "Copied"))
        }
        action(t("复制原文", "Copy original"), original.isNotEmpty()) {
            copyText("OpenLess original", original, t("原文已复制", "Original copied"))
        }
        val shareText = buildString {
            if (record.finalText.isNotBlank()) append(t("结果", "Result")).append("\n").append(record.finalText)
            if (original.isNotBlank()) {
                if (isNotEmpty()) append("\n\n")
                append(t("原文", "Original")).append("\n").append(original)
            }
        }
        action(t("分享文本", "Share text"), shareText.isNotEmpty()) {
            val share = Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"
                putExtra(Intent.EXTRA_SUBJECT, "OpenLess $date")
                putExtra(Intent.EXTRA_TEXT, shareText)
            }
            context.startActivity(Intent.createChooser(share, t("分享到…", "Share via…")))
        }
        onDelete?.let { delete -> action(t("删除记录", "Delete history entry"), true, delete) }
        applyScrollRestore()
    }
}
