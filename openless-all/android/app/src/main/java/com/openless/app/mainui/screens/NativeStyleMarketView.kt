package com.openless.app.mainui.screens

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import androidx.lifecycle.ViewModel
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Cached query/results survive detail and Activity recreation. Categories filter only actual returned tags. */
class NativeMarketState : ViewModel() {
    data class Search(val query: String, val sort: String)
    var query = ""
    var sort = "popular"
    var category: String? = null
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
    var detailId: String? = null
    var contentOpen = false
    var contentSegment = 0
    var detailScroll = 0
    fun key() = Search(query.trim(), sort)
}

internal class NativeStyleMarketView(context: Context, private val gateway: NativeUiGateway,
    private val state: NativeMarketState, private val theme: MainUiTheme, private val onDetail: (NativeMarketPack) -> Unit,
    private val commands: Set<String> = setOf("list_style_packs", "list_native_marketplace", "install_native_marketplace_pack", "activate_native_style")
) : LinearLayout(context) {
    private val main = Handler(Looper.getMainLooper())
    private val scope = gateway.openScope()
    private var request: NativeCommandQueue.Call? = null
    private var debounce: Runnable? = null
    private var closed = false
    private var loading = false
    private var failedLimit: Int? = null
    private var uncertain = false
    private var pendingInstallId: String? = null
    private var installedRetrying = false
    private var initialInstallReadFailed = false
    private var pullProgress = 0f
    private var heightAnimation: android.animation.ValueAnimator? = null
    var busy = false
        private set
    val canRefresh get() = !closed && !busy && !loading && debounce == null
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    val searchBar = NativeMarketSearchBar(context, state.query, theme) { value ->
        if (!closed && !busy) {
            state.query = value; state.category = null
            invalidateRequest(); state.failure = false
            renderCategories(); drawRows(); updateFeedback()
            val key = state.key(); val epoch = state.epoch
            debounce = Runnable { debounce = null; if (!closed && state.epoch == epoch) search(key, 20) }.also { main.postDelayed(it, 280L) }
        }
    }
    private val list = MainUiViews.column(context)
    private val feedback = MainUiViews.column(context)
    private val footer = MainUiViews.column(context)
    private val tagRow = LinearLayout(context).apply { orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
    private val tags = HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false; addView(tagRow, android.widget.FrameLayout.LayoutParams(-2, -2)) }
    private var drawnTags: List<String>? = null
    private var drawnCategory: String? = null
    private var sortControl: NativeSegmentedControl? = null
    private val cards = linkedMapOf<String, NativeMarketCard>()
    private val pullText = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val spinner = android.widget.ProgressBar(context).apply { isIndeterminate = true }
    private val pull = LinearLayout(context).apply {
        gravity = Gravity.CENTER
        addView(spinner, LayoutParams(context.dp(16), context.dp(16)).apply { marginEnd = context.dp(8) })
        addView(pullText)
        visibility = GONE
    }
    private val skeletons = MainUiViews.column(context).apply {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        repeat(4) { addView(MainUiViews.card(context, theme).apply {
            minimumHeight = context.dp(92)
            repeat(3) { line -> addView(View(context).apply { background = rounded(theme.outline, context.dp(4f)) },
                LayoutParams(context.dp(if (line == 0) 130 else if (line == 1) 230 else 90), context.dp(10)).apply { bottomMargin = context.dp(8) }) }
        }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) }) }
    }
    /** Revealed by the top-right more button; the market keeps a clean summary/detail toolbar by default. */
    val filterPanel = LinearLayout(context).apply {
        orientation = VERTICAL
        addView(NativeSegmentedControl(context, listOf(t("热门", "Popular"), t("最新", "Newest")), theme) {
            if (!closed && !busy) { state.sort = if (it == 0) "popular" else "new"; state.category = null; search(state.key(), 20) }
        }.apply { select(if (state.sort == "new") 1 else 0, animate = false); sortControl = this }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(8) })
    }
    internal fun tagStripForTest(): View = tags
    fun showFilters() {
        if (closed || busy) return
    }
    init {
        orientation = VERTICAL
        addView(filterPanel, LayoutParams(-1, -2).apply { bottomMargin = context.dp(10) })
        addView(tags, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        addView(pull, LayoutParams(-1, 0))
        addView(feedback); addView(skeletons); addView(list); addView(footer)
        drawRows(); updateFeedback(); readInstalled()
        if (state.attemptedKey != state.key()) search(state.key(), 20)
    }
    fun refresh() { if (canRefresh) search(state.key(), currentLimit()) }
    fun setPullProgress(progress: Float) { if (!closed) { pullProgress = progress.coerceIn(0f, 1f); renderPull(direct = progress > 0f) } }
    private fun renderPull(direct: Boolean = false) {
        val target = if (pullProgress > 0f) (context.dp(48) * pullProgress).toInt() else if (loading && state.rows.isNotEmpty()) context.dp(28) else 0
        spinner.visibility = if (loading) VISIBLE else GONE
        pullText.text = when { loading -> t("正在刷新…", "Refreshing…"); pullProgress >= 1f -> t("松手刷新", "Release to refresh"); else -> t("下拉刷新", "Pull to refresh") }
        heightAnimation?.cancel(); heightAnimation = null
        fun height(value: Int) { pull.visibility = if (value > 0) VISIBLE else GONE; pull.layoutParams = pull.layoutParams.apply { height = value } }
        if (direct || !isLaidOut || !nativeMotionEnabled() || pull.height == target) height(target)
        else {
            heightAnimation = android.animation.ValueAnimator.ofInt(pull.height, target).apply {
                duration = 180L
                addUpdateListener { height(it.animatedValue as Int) }; start()
            }
        }
    }
    private fun currentLimit() = if (state.resultKey == state.key()) state.limit else 20
    private fun invalidateRequest() {
        debounce?.let(main::removeCallbacks); debounce = null
        request?.cancel(); request = null
        state.epoch++; loading = false; failedLimit = null
    }
    private fun search(key: NativeMarketState.Search, limit: Int, append: Boolean = false) {
        if (closed || busy) return
        invalidateRequest()
        val epoch = state.epoch
        loading = true; state.failure = false; updateFeedback()
        val args = JSONObject().put("query", key.query).put("sort", key.sort).put("limit", limit)
        request = gateway.invoke(scope, "list_native_marketplace", args, NativeScreenData::marketplace) { reply ->
            if (closed || state.epoch != epoch || key != state.key()) return@invoke
            loading = false; state.attemptedKey = key
            reply.fold({ rows ->
                val previous = if (append && state.resultKey == key) state.rows else emptyList()
                state.rows = (previous + rows).distinctBy { it.id }
                state.resultKey = key; state.limit = limit
                state.hasMore = rows.size >= limit && limit < 200 && (!append || state.rows.size > previous.size)
                drawRows()
            }, { state.failure = true; failedLimit = limit })
            updateFeedback()
        }
    }
    private fun renderCategories() {
        val actual = state.rows.flatMap { it.tags }.distinctBy { it.lowercase(java.util.Locale.ROOT) }.take(16)
        if (state.category != null && state.category !in actual) state.category = null
        tags.visibility = if (actual.isEmpty()) GONE else VISIBLE
        if (actual == drawnTags && state.category == drawnCategory) return
        drawnTags = actual; drawnCategory = state.category; tagRow.removeAllViews()
        (if (actual.isEmpty()) emptyList() else listOf<String?>(null) + actual).forEach { tag ->
            tagRow.addView(MainUiViews.action(context, tag ?: t("全部", "All"), theme, false) {
                if (!busy && !closed) { state.category = tag; renderCategories(); drawRows(); updateFeedback() }
            }.apply {
                isSelected = state.category == tag
                background = rounded(if (isSelected) theme.accentSoft else theme.surface, context.dp(24f), theme.outline)
            }, LayoutParams(-2, context.dp(48)).apply { marginEnd = context.dp(8) })
        }
    }
    private fun updateFeedback() {
        feedback.removeAllViews(); footer.removeAllViews()
        searchBar.setControlsEnabled(!busy); sortControl?.setControlsEnabled(!busy)
        for (index in 0 until tagRow.childCount) tagRow.getChildAt(index).isEnabled = !busy
        val key = state.key()
        skeletons.visibility = if (loading && state.rows.isEmpty()) VISIBLE else GONE
        renderPull()
        if (state.failure && state.attemptedKey == key) {
            val label = if (state.rows.isEmpty()) t("无法加载市场", "Could not load market") else t("刷新失败，保留上次结果", "Refresh failed; showing previous results")
            feedback.addView(MainUiViews.card(context, theme).apply {
                addView(MainUiViews.text(context, label, 17f, theme.text, true))
                addView(MainUiViews.text(context, t("联网后重试，本地已安装风格不受影响。", "Retry when connected. Installed styles remain available."), 13f, theme.secondaryText))
                addView(MainUiViews.action(context, t("重试", "Retry"), theme, false) {
                    val limit = failedLimit ?: currentLimit(); search(key, limit, append = state.resultKey == key && limit > state.limit)
                })
            }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        } else if (!loading && state.resultKey == key && state.rows.isEmpty()) {
            feedback.addView(vocabularyEmpty(context, t("没有匹配的风格", "No matching styles"), t("换个关键词，或清空后浏览全部模板", "Try another keyword, or clear the search to browse all styles"), theme))
            feedback.addView(MainUiViews.action(context, t("清空搜索", "Clear search"), theme, false) { searchBar.clearQuery() })
        }
        if (initialInstallReadFailed && !state.installedKnown && !installedRetrying) footer.addView(MainUiViews.action(context, t("重新读取安装状态", "Reload installation status"), theme, false) { if (!busy) readInstalled() })
        if (state.resultKey == key && state.limit >= 200 && state.rows.size >= 200) footer.addView(MainUiViews.text(context,
            t("已展示前 200 项，可缩小搜索范围查看更多。", "Showing the first 200 items. Narrow the search to find more."), 12f, theme.secondaryText))
        if (state.category != null) footer.addView(MainUiViews.text(context, t("标签仅筛选当前结果", "Tags filter the current results"), 12f, theme.secondaryText))
        if (state.rows.isNotEmpty() && state.resultKey != key) feedback.addView(MainUiViews.text(context, t("下方保留上次查询结果", "Previous query results remain below"), 12f, theme.secondaryText))
        if (!loading && !busy && state.resultKey == key && state.hasMore && !state.failure) footer.addView(
            MainUiViews.action(context, t("加载更多", "Load more"), theme, false) { search(key, (state.limit + 20).coerceAtMost(200), append = true) })
    }
    private fun bindCard(pack: NativeMarketPack, card: NativeMarketCard) {
        val installed = NativeScreenData.installedMatch(state.installed.takeIf { state.installedKnown }.orEmpty(), pack.id)
        val command = if (installed == null) "install_native_marketplace_pack" else "activate_native_style"
        card.bind(pack, installed, state.installedKnown, busy && pendingInstallId == pack.id, !busy && !uncertain && command in commands)
        card.visibility = if (state.category == null || state.category in pack.tags) VISIBLE else GONE
    }
    private fun drawRows() {
        renderCategories()
        val ids = state.rows.map { it.id }.toSet()
        cards.keys.filter { it !in ids }.forEach { id -> cards.remove(id)?.let(list::removeView) }
        state.rows.forEachIndexed { index, pack ->
            val card = cards.getOrPut(pack.id) {
                NativeMarketCard(context, theme, open = {
                    if (!closed && !busy) state.rows.firstOrNull { it.id == pack.id }?.let(onDetail)
                }, acquire = { acquire(pack.id) }).also {
                    list.addView(it, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
                }
            }
            if (list.indexOfChild(card) != index) { list.removeView(card); list.addView(card, index) }
            bindCard(pack, card)
        }
    }
    fun refreshInstalledPresentation() { if (!closed) { drawRows(); updateFeedback() } }
    private fun readInstalled() {
        val ticket = ++state.installationEpoch
        installedRetrying = true
        if ("list_style_packs" !in commands) { busy = false; installedRetrying = false; state.installedKnown = false; drawRows(); updateFeedback(); return }
        gateway.invoke(scope, "list_style_packs", decode = NativeScreenData::installedStyles) { reply ->
            if (closed || ticket != state.installationEpoch) return@invoke
            busy = false; pendingInstallId = null; installedRetrying = false
            state.installedKnown = reply.isSuccess; uncertain = reply.isFailure
            initialInstallReadFailed = reply.isFailure
            reply.getOrNull()?.let { state.installed = it }
            drawRows(); updateFeedback()
        }
    }
    private fun acquire(id: String) {
        if (closed || busy || uncertain || !state.installedKnown) return
        val installed = NativeScreenData.installedMatch(state.installed, id)
        if (installed?.active == true) return
        val command = if (installed == null) "install_native_marketplace_pack" else "activate_native_style"
        if (command !in commands) return
        val target = installed?.id ?: id
        busy = true; pendingInstallId = id; state.installationEpoch++
        drawRows(); updateFeedback()
        gateway.invoke(scope, command, JSONObject().put("id", target), decode = { value ->
            val pack = NativeScreenData.installedStyles(org.json.JSONArray().put(value)).single()
            check(if (command == "activate_native_style") pack.id == target && pack.active else pack.id == id || pack.originPackId == id)
            pack
        }) { reply ->
            if (closed) return@invoke
            reply.fold({ pack ->
                if (pack.active) state.installed = state.installed.map { it.copy(active = false) }
                state.installed = state.installed.filterNot { it.id == pack.id } + pack
                NativeToast.show(context, if (command == "activate_native_style") t("已切换风格", "Style selected") else t("已安装", "Installed"), theme)
            }, {
                uncertain = true; state.installedKnown = false
                NativeToast.show(context, t("操作未确认，正在核对安装状态，不会自动重试", "Operation not confirmed. Checking installation; no automatic retry."), theme)
            })
            readInstalled()
        }
    }
    fun close() { closed = true; invalidateRequest(); heightAnimation?.cancel(); scope.close() }
}

internal fun marketMeta(pack: NativeMarketPack, copy: MainUiCopy): String = listOfNotNull(
    pack.author.takeIf(String::isNotBlank)?.let { "@$it" }, pack.downloads?.let { copy.text("下载 $it", "$it downloads") },
    pack.likes?.let { copy.text("喜欢 $it", "$it likes") }
).joinToString(" · ")
