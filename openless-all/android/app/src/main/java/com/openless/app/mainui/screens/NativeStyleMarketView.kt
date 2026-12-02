package com.openless.app.mainui.screens

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.View
import android.widget.LinearLayout
import androidx.lifecycle.ViewModel
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Cached results stay alive across view recreation and tab changes. Requests belong to the view. */
class NativeMarketState : ViewModel() {
    data class Search(val query: String, val sort: String)
    var query = ""
    var sort = "popular"
    var rows = emptyList<NativeMarketPack>()
    var installed = emptyList<NativeStyle>()
    var resultKey: Search? = null
    var attemptedKey: Search? = null
    var hasMore = false
    var limit = 20
    var epoch = 0L
    var failure = false
    var installedKnown = false
    var installationEpoch = 0L
    fun key() = Search(query.trim(), sort)
}

internal class NativeStyleMarketView(context: Context, private val gateway: NativeUiGateway,
    private val state: NativeMarketState, private val theme: MainUiTheme, private val onDetail: (NativeMarketPack) -> Unit
) : LinearLayout(context) {
    private val main = Handler(Looper.getMainLooper())
    private val scope = gateway.openScope()
    private var request: NativeCommandQueue.Call? = null
    private var debounce: Runnable? = null
    private var closed = false
    private var loading = false
    private var failedLimit: Int? = null
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val list = MainUiViews.column(context)
    private val feedback = MainUiViews.column(context)
    private val footer = MainUiViews.column(context)
    private val badges = mutableMapOf<String, android.widget.TextView>()
    fun refreshInstalledPresentation() { if (!closed) { drawRows(); updateFeedback() } }
    private fun bindBadge(id: String, badge: android.widget.TextView) {
        val installed = NativeScreenData.installedMatch(state.installed.takeIf { state.installedKnown }.orEmpty(), id)
        badge.text = if (installed?.active == true) t("当前使用", "Current") else t("已安装", "Installed")
        badge.visibility = if (installed == null) View.GONE else View.VISIBLE
    }
    private var drawnRows: List<NativeMarketPack>? = null
    private var drawnInstalled: List<NativeStyle>? = null
    private var drawnInstalledKnown = false
    init {
        orientation = VERTICAL
        addView(NativeSearchBar(context, t("搜索风格", "Search styles"), state.query, theme) { value ->
            state.query = value
            invalidateRequest()
            state.failure = false
            updateFeedback()
            val key = state.key()
            val epoch = state.epoch
            debounce = Runnable { if (!closed && state.epoch == epoch) search(key, 20) }.also { main.postDelayed(it, 280L) }
        })
        addView(NativeSegmentedControl(context, listOf(t("热门", "Popular"), t("最新", "Newest")), theme) {
            state.sort = if (it == 0) "popular" else "new"
            search(state.key(), 20)
        }.apply { select(if (state.sort == "new") 1 else 0, animate = false) },
            LayoutParams(-1, -2).apply { topMargin = context.dp(10) })
        addView(MainUiViews.action(context, t("刷新市场", "Refresh market"), theme, false) {
            search(state.key(), currentLimit())
        }, LayoutParams(-2, -2).apply { topMargin = context.dp(8) })
        addView(feedback); addView(list); addView(footer)
        drawRows(); updateFeedback()
        val installedTicket = ++state.installationEpoch
        gateway.invoke(scope, "list_style_packs", decode = NativeScreenData::installedStyles) { reply ->
            if (!closed && installedTicket == state.installationEpoch) {
                state.installedKnown = reply.isSuccess
                reply.getOrNull()?.let { state.installed = it }
                drawRows(); updateFeedback()
            }
        }
        if (state.attemptedKey != state.key()) search(state.key(), 20)
    }
    private fun currentLimit() = if (state.resultKey == state.key()) state.limit else 20
    private fun invalidateRequest() {
        debounce?.let(main::removeCallbacks); debounce = null
        request?.cancel(); request = null
        state.epoch++
        loading = false
        failedLimit = null
    }
    private fun search(key: NativeMarketState.Search, limit: Int, append: Boolean = false) {
        if (closed) return
        invalidateRequest()
        val epoch = state.epoch
        loading = true
        state.failure = false
        updateFeedback()
        val args = JSONObject().put("query", key.query).put("sort", key.sort).put("limit", limit)
        request = gateway.invoke(scope, "list_native_marketplace", args, NativeScreenData::marketplace) { reply ->
            if (closed || state.epoch != epoch || key != state.key()) return@invoke
            loading = false
            state.attemptedKey = key
            reply.fold({ rows ->
                val previous = if (append && state.resultKey == key) state.rows else emptyList()
                state.rows = (previous + rows).distinctBy { it.id }
                state.resultKey = key
                state.limit = limit
                state.hasMore = rows.size >= limit && limit < 200 && (!append || state.rows.size > previous.size)
                drawRows()
            }, {
                state.failure = true
                failedLimit = limit
            })
            updateFeedback()
        }
    }
    private fun updateFeedback() {
        feedback.removeAllViews(); footer.removeAllViews()
        val key = state.key()
        if (state.failure && state.attemptedKey == key) {
            val label = if (state.rows.isEmpty()) t("无法加载市场", "Could not load market")
            else t("刷新失败，保留上次结果", "Refresh failed; showing previous results")
            feedback.addView(MainUiViews.card(context, theme).apply {
                addView(MainUiViews.text(context, label, 14f, theme.danger))
                addView(MainUiViews.action(context, t("重试", "Retry"), theme, false) {
                    val limit = failedLimit ?: currentLimit()
                    search(key, limit, append = state.resultKey == key && limit > state.limit)
                })
            }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        } else if (loading) feedback.addView(MainUiViews.text(context, t("正在读取风格…", "Loading styles…"), 14f, theme.secondaryText))
        else if (state.resultKey == key && state.rows.isEmpty()) feedback.addView(MainUiViews.text(context,
            t("没有匹配的风格", "No matching styles"), 16f, theme.secondaryText))
        if (state.resultKey == key && state.limit >= 200 && state.rows.size >= 200) feedback.addView(MainUiViews.text(context,
            t("已展示前 200 项，可缩小搜索范围查看更多。", "Showing the first 200 items. Narrow the search to find more."), 12f, theme.secondaryText))
        if (!state.installedKnown) feedback.addView(MainUiViews.text(context,
            t("已安装状态尚未确认", "Installed status is not yet confirmed"), 12f, theme.secondaryText))
        if (state.rows.isNotEmpty() && state.resultKey != key) feedback.addView(MainUiViews.text(context,
            t("下方保留上次查询结果", "Previous query results remain below"), 12f, theme.secondaryText))
        if (!loading && state.resultKey == key && state.hasMore && !state.failure) footer.addView(
            MainUiViews.action(context, t("加载更多", "Load more"), theme, false) { search(key, (state.limit + 20).coerceAtMost(200), append = true) })
    }
    private fun drawRows() {
        if (drawnRows == state.rows && drawnInstalled == state.installed && drawnInstalledKnown == state.installedKnown) return
        if (drawnRows == state.rows) {
            badges.forEach { (id, badge) -> bindBadge(id, badge) }
            drawnInstalled = state.installed; drawnInstalledKnown = state.installedKnown
            return
        }
        val oldRows = drawnRows
        val appendOnly = oldRows != null && drawnInstalled == state.installed && drawnInstalledKnown == state.installedKnown && state.rows.take(oldRows.size) == oldRows
        if (!appendOnly) { list.removeAllViews(); badges.clear() }
        val additions = if (appendOnly) state.rows.drop(checkNotNull(oldRows).size) else state.rows
        drawnRows = state.rows; drawnInstalled = state.installed; drawnInstalledKnown = state.installedKnown
        additions.forEach { pack ->
            val card = MainUiViews.card(context, theme).apply {
                background = ripple(theme.surface, context.dp(24f), theme.outline, theme.accent)
                val head = LinearLayout(context).apply { orientation = HORIZONTAL }
                head.addView(MainUiViews.text(context, pack.name, 17f, theme.text, true).apply {
                    maxLines = 1; ellipsize = TextUtils.TruncateAt.END
                }, LayoutParams(0, -2, 1f))
                head.addView(MainUiViews.text(context, "", 12f, theme.accent, true).apply {
                    setPadding(context.dp(8), context.dp(2), context.dp(8), context.dp(2))
                    background = rounded(theme.accentSoft, context.dp(14f))
                    badges[pack.id] = this
                    bindBadge(pack.id, this)
                })
                addView(head)
                addView(MainUiViews.text(context, pack.description, 15f, theme.secondaryText).apply {
                    maxLines = 2; ellipsize = TextUtils.TruncateAt.END
                }, LayoutParams(-1, -2).apply { topMargin = context.dp(4) })
                val meta = marketMeta(pack, copy)
                if (meta.isNotBlank()) addView(MainUiViews.text(context, meta, 12f, theme.secondaryText),
                    LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
                isFocusable = true
                setOnClickListener { if (!closed) onDetail(pack) }
            }
            list.addView(card, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        }
    }
    fun close() {
        closed = true
        invalidateRequest()
        scope.close()
    }
}

internal fun marketMeta(pack: NativeMarketPack, copy: MainUiCopy): String = listOfNotNull(
    pack.author.takeIf { it.isNotBlank() }?.let { "@$it" },
    pack.tags.take(4).joinToString(" · ").takeIf { it.isNotBlank() },
    pack.downloads?.let { copy.text("下载 $it", "$it downloads") },
    pack.likes?.let { copy.text("赞 $it", "$it likes") }
).joinToString(" · ")
