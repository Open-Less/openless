package com.openless.app.mainui.screens

import android.content.Context
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import java.time.LocalDate

/** Transient filters survive detail navigation and configuration changes, never persist transcripts. */
class NativeHistoryState : androidx.lifecycle.ViewModel() {
    var query = ""
    var filter = 0
}

/** Presentation only. Pagination and deletion acknowledgements remain owned by the route. */
internal class NativeHistoryListView(context: Context, private val theme: MainUiTheme,
    private val state: NativeHistoryState, private val open: (NativeHistoryRecord) -> Unit,
    private val requestMore: () -> Unit
) : LinearLayout(context), AutoCloseable {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val formatting = NativeHistoryFormatting()
    private val entries = linkedMapOf<String, NativeHistoryRecord>()
    private val slots = linkedMapOf<String, View>()
    private val headings = linkedMapOf<LocalDate?, View>()
    private val list = MainUiViews.column(context)
    private val removal = NativeRowRemovalAnimator(list)
    private val summary = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val more = MainUiViews.action(context, t("加载更多", "Load more"), theme, false) { requestMore() }
    private val empty = MainUiViews.card(context, theme, 24)
    private var total = 0
    private var complete = false
    private var loading = true
    private var closed = false
    private var deleting = false
    private var failed = false
    private val searching get() = state.query.isNotBlank() || state.filter != 0
    init {
        orientation = VERTICAL
        addView(MainUiViews.text(context, t("每一次表达，都在这里", "Your words, all in one place"), 14f, theme.secondaryText),
            LayoutParams(-1, -2).apply { bottomMargin = context.dp(18) })
        addView(NativeSearchBar(context, t("搜索记录内容", "Search transcripts"), state.query, theme) {
            state.query = it; render(); loadSearchRemainder()
        }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        addView(NativeSegmentedControl(context, listOf(t("全部", "All"), t("有录音", "Audio"), t("未完成", "Incomplete")), theme) {
            state.filter = it; render(); loadSearchRemainder()
        }.apply { select(state.filter, animate = false) }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(18) })
        addView(summary, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        addView(list, LayoutParams(-1, -2))
        addView(empty, LayoutParams(-1, -2))
        addView(more, LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        render()
    }
    fun loading() { loading = true; failed = false; renderStatus() }
    fun failed() { loading = false; failed = true; renderStatus() }
    fun append(page: NativeListPage<NativeHistoryRecord>, finished: Boolean) {
        if (closed) return
        page.items.forEach { entries[it.id] = it }
        total = page.total; complete = finished; loading = false; failed = false
        render(); loadSearchRemainder()
    }
    private fun loadSearchRemainder() {
        // Search covers the entire retained history, not just the first visible page.
        if (!closed && searching && !complete && !loading && !deleting && !failed) requestMore()
    }
    private fun matches(row: NativeHistoryRecord): Boolean {
        val query = state.query.trim()
        return (state.filter != 1 || row.hasAudio == true) && (state.filter != 2 || row.errorCode != null) &&
            (query.isEmpty() || listOf(row.finalText, row.raw, row.original).any { it.contains(query, ignoreCase = true) })
    }
    private fun renderStatus() {
        val count = entries.values.count(::matches)
        summary.text = when {
            failed -> t("读取失败，已加载的记录仍保留，请重试。", "Could not load. Loaded records are retained; please retry.")
            loading && entries.isEmpty() -> t("正在读取记录…", "Loading records…")
            searching && !complete -> t("已找到 $count 项 · 仍在搜索其余记录…", "$count matches · searching remaining records…")
            searching -> t("找到 $count 项记录", "$count matching records")
            else -> t("已显示 ${entries.size} / $total 项", "Showing ${entries.size} of $total items")
        }
        more.text = if (failed) t("重新读取", "Retry") else t("加载更多", "Load more")
        more.visibility = if (failed || (!complete && !searching && entries.isNotEmpty())) VISIBLE else GONE
        more.isEnabled = !loading && !deleting
    }
    private fun render() {
        if (closed) return
        if (deleting) return
        renderStatus()
        list.removeAllViews(); slots.clear(); headings.clear(); empty.removeAllViews()
        val visible = entries.values.filter(::matches).sortedWith(compareByDescending<NativeHistoryRecord> {
            formatting.localDate(it.createdAt)
        }.thenByDescending { runCatching { java.time.OffsetDateTime.parse(it.createdAt).toInstant() }.getOrNull() })
        visible.groupBy { formatting.localDate(it.createdAt) }.forEach { (day, rows) ->
            val heading = MainUiViews.text(context, formatting.group(day, LocalDate.now(), copy), 14f, theme.secondaryText, true).apply {
                setPadding(context.dp(4), context.dp(8), 0, context.dp(10))
                if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
            }
            headings[day] = heading
            list.addView(heading, LayoutParams(-1, -2))
            rows.forEach { row ->
                val slot = MainUiViews.column(context).apply {
                    setPadding(0, 0, 0, context.dp(12))
                    addView(NativeHistoryCard(context, row, formatting, theme, copy) { if (!deleting && !closed) open(row) }, LayoutParams(-1, -2))
                }
                slots[row.id] = slot; list.addView(slot, LayoutParams(-1, -2))
            }
        }
        empty.visibility = if (visible.isEmpty() && !loading && (complete || !searching)) VISIBLE else GONE
        if (empty.visibility == VISIBLE) {
            empty.addView(MainUiViews.text(context, if (searching) t("没有匹配的记录", "No matching records") else t("还没有历史记录", "No history yet"), 20f, theme.text, true))
            empty.addView(MainUiViews.text(context, if (searching) t("试试其他关键词，或切换筛选条件。", "Try another keyword or change the filter.") else t("完成一次语音输入后，文字会保留在这里。", "Your completed dictations will appear here."), 14f, theme.secondaryText), LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        }
    }
    fun removeConfirmed(id: String, done: () -> Unit = {}) {
        if (closed || deleting) return
        deleting = true; renderStatus()
        val entry = entries[id]
        val day = entry?.let { formatting.localDate(it.createdAt) }
        val removeHeading = entry != null && slots.containsKey(id) && entries.values.count {
            slots.containsKey(it.id) && formatting.localDate(it.createdAt) == day
        } == 1
        removal.remove(listOfNotNull(slots[id], if (removeHeading) headings[day] else null)) {
            if (closed) return@remove
            if (entries.remove(id) != null) total = (total - 1).coerceAtLeast(0)
            deleting = false; render(); done(); loadSearchRemainder()
        }
    }
    override fun close() { closed = true; removal.close() }
}
