package com.openless.app.mainui.screens

import android.app.Activity
import android.content.DialogInterface
import android.content.Intent
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.capture.MainRecordingPort
import com.openless.app.mainui.capture.MainRecordingCard
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeRuntime
import com.openless.app.OpenLessOverlayService
import com.openless.app.OpenLessApplication
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject
import java.time.LocalDate

/** One visible route's Views/requests. dispose closes only its scope, never the process host. */
class NativeMainScreen(
    private val activity: Activity,
    private val gateway: NativeUiGateway,
    val destination: MainDestination,
    private val section: StyleSection,
    private val capabilities: NativeMainCapabilities,
    private val uncertainMutation: Boolean = false,
    private val recordingPort: MainRecordingPort? = null,
    private val microphoneGranted: Boolean = false,
    private val onRecordingStart: () -> Unit = {},
    private val navigate: (MainDestination) -> Unit,
    private val openHistoryDetail: (NativeHistoryRecord) -> Unit,
    private val restoredHistoryItems: Int = 0,
    private val settingsRoute: NativeSettingsRoute? = null,
    private val openSettingsPage: (NativeSettingsRoute?) -> Unit = {},
    private val accountFlow: NativeAccountFlow? = null,
    private val settingsHomeState: NativeSettingsHomeState = NativeSettingsHomeState(),
    private val marketState: NativeMarketState = NativeMarketState(),
    private val openStyleDetail: (NativeMarketPack) -> Unit = {},
    private val theme: MainUiTheme = MainUiTheme.from(activity),
    private val onThemeChanged: (String) -> Unit = {},
    private val onBack: () -> Unit = {},
    private val modalChanged: (Boolean) -> Unit
) {
    private val copy = MainUiCopy()
    private val scope = gateway.openScope()
    val scroll = ScrollView(activity).apply { isFillViewport = true; clipToPadding = false }
    private val content = MainUiViews.column(activity, MainUiSpace.PAGE)
    val navigationBar = android.widget.FrameLayout(activity)
    private var largeTitle: android.widget.TextView? = null
    private val compactTitle = MainUiViews.text(activity, "", 17f, theme.text, true).apply {
        gravity = android.view.Gravity.CENTER
        maxLines = 1
        ellipsize = android.text.TextUtils.TruncateAt.END
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    private fun bindNavigation(focusSearch: Boolean = false) {
        navigationBar.removeAllViews()
        val route = settingsRoute
        val secondary = route != null || !MainDockModel.isRoot(destination, section)
        compactTitle.text = route?.let { settingsTitle(it.page) } ?: title()
        navigationBar.addView(compactTitle, android.widget.FrameLayout.LayoutParams(-1, -1).apply {
            marginStart = activity.dp(64); marginEnd = activity.dp(64)
        })
        if (secondary) navigationBar.addView(MainUiViews.action(activity, "‹", theme, false) {
            if (!isBusy && !hasModal) {
                if (route != null) openSettingsPage(route.parent) else onBack()
            }
        }.apply {
            textSize = 28f
            contentDescription = t("返回", "Back")
            background = dockGlass(activity, theme)
            setPadding(0, 0, 0, 0)
        }, android.widget.FrameLayout.LayoutParams(activity.dp(48), activity.dp(48), android.view.Gravity.START or android.view.Gravity.CENTER_VERTICAL).apply {
            marginStart = activity.dp(16)
        })
        if (destination == MainDestination.VOCABULARY) navigationBar.addView(MainUiViews.action(activity, "+", theme, false) {
            if (!isBusy && !hasModal) vocabularyEditor(null)
        }.apply { contentDescription = t("添加词条", "Add phrase"); background = dockGlass(activity, theme) },
            android.widget.FrameLayout.LayoutParams(activity.dp(48), activity.dp(48), android.view.Gravity.END or android.view.Gravity.CENTER_VERTICAL).apply { marginEnd = activity.dp(16) })
        if (destination == MainDestination.SETTINGS && route == null) {
            if (settingsHomeState.searchOpen) {
                val search = NativeSearchBar(activity, t("搜索设置项…", "Search settings…"), settingsHomeState.query, theme) { query ->
                    if (!disposed) { settingsHomeState.query = query; settingsHomeView?.filter(query) }
                }
                navigationBar.addView(search, android.widget.FrameLayout.LayoutParams(-1, -2, android.view.Gravity.CENTER_VERTICAL).apply {
                    marginStart = activity.dp(16); marginEnd = activity.dp(72)
                })
                if (focusSearch) search.post {
                    if (!disposed && settingsHomeState.searchOpen && search.isAttachedToWindow) {
                        val input = search.getChildAt(0)
                        input.requestFocus()
                        (activity.getSystemService(android.content.Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager)
                            .showSoftInput(input, android.view.inputmethod.InputMethodManager.SHOW_IMPLICIT)
                    }
                }
                navigationBar.addView(MainUiViews.action(activity, "×", theme, false) { closeSettingsSearch() }.apply {
                    contentDescription = t("关闭搜索", "Close search"); setPadding(0, 0, 0, 0); background = dockGlass(activity, theme)
                }, android.widget.FrameLayout.LayoutParams(activity.dp(48), activity.dp(48), android.view.Gravity.END or android.view.Gravity.CENTER_VERTICAL).apply { marginEnd = activity.dp(16) })
            } else {
                val searchButton = android.widget.ImageButton(activity).apply {
                    setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.SEARCH, theme.text))
                    background = dockGlass(activity, theme)
                    setPadding(activity.dp(12), activity.dp(12), activity.dp(12), activity.dp(12))
                    contentDescription = t("搜索设置", "Search settings")
                    setOnClickListener { if (!disposed) { settingsHomeState.searchOpen = true; bindNavigation(focusSearch = true) } }
                }
                navigationBar.addView(searchButton, android.widget.FrameLayout.LayoutParams(activity.dp(48), activity.dp(48), android.view.Gravity.END or android.view.Gravity.CENTER_VERTICAL).apply { marginEnd = activity.dp(16) })
            }
        }
        fun progress() {
            val p = (scroll.scrollY / activity.dp(36f)).coerceIn(0f, 1f)
            compactTitle.alpha = if (destination == MainDestination.SETTINGS && settingsRoute == null && settingsHomeState.searchOpen) 0f else p
            largeTitle?.alpha = 1f - p
            navigationBar.background = android.graphics.drawable.GradientDrawable(android.graphics.drawable.GradientDrawable.Orientation.TOP_BOTTOM,
                intArrayOf(theme.canvas, (theme.canvas and 0x00ffffff) or ((p * 245).toInt() shl 24)))
        }
        scroll.setOnScrollChangeListener { _, _, _, _, _ -> progress() }
        progress()
    }
    private var dialog: NativeSheetDialog? = null
    private var mutationBusy = false
    private var mutationUncertain = false
    private var disposed = false
    private var viewEpoch = 0L
    private var pendingReads = 0
    private var restoreY: Int? = null
    private var recordingCard: MainRecordingCard? = null
    private var vocabularySelected = 0
    private var overlayStatus: MainSettingsRow? = null
    private var settingsHomeView: NativeSettingsHomeView? = null
    private var inputView: NativeInputSettingsView? = null
    private var shizukuView: NativeShizukuSettingsView? = null
    private var accountView: NativeAccountSettingsView? = null
    private var channelForm: NativeChannelEditorView? = null
    private var localModelsView: NativeLocalModelsView? = null
    private var advancedView: NativeAdvancedSettingsView? = null
    private var speechView: NativeSpeechSettingsView? = null
    private val settingsWords = NativeSettingsCopy()
    private var marketView: NativeStyleMarketView? = null
    private var vocabularyQuery = ""
    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    private var vocabularyScope: NativeCommandQueue.Scope? = null
    private var vocabularySearch: Runnable? = null
    private var vocabularyPending = false
    private fun cancelVocabularyRead() {
        vocabularySearch?.let(main::removeCallbacks); vocabularySearch = null
        vocabularyScope?.close(); vocabularyScope = null
        vocabularyPending = false
    }
    var historyItemsShown: Int = 0
        private set
    val hasModal: Boolean get() = dialog != null || accountView?.hasModal == true || channelForm?.hasModal == true || localModelsView?.hasModal == true || shizukuView?.hasModal == true
    val isBusy: Boolean get() = mutationBusy || accountView?.busy == true || channelForm?.busy == true || localModelsView?.busy == true || shizukuView?.busy == true || speechView?.busy == true
    val hasLiveRecording: Boolean get() = recordingCard?.hasLiveRecording == true
    fun bindRecordingPermission(granted: Boolean, pending: Boolean = false, message: String = "") {
        recordingCard?.bindPermission(granted, pending, message)
    }
    private fun t(zh: String, en: String) = copy.text(zh, en)

    init {
        scroll.setPadding(0, activity.dp(56), 0, 0)
        scroll.addView(content)
        scroll.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyScrollRestore() }
        content.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyScrollRestore() }
        scroll.setOnTouchListener { _, event ->
            if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN) restoreY = null
            false
        }
        render()
    }

    fun closeSettingsSearch(): Boolean {
        if (destination != MainDestination.SETTINGS || settingsRoute != null || !settingsHomeState.searchOpen) return false
        settingsHomeState.searchOpen = false; settingsHomeState.query = ""
        settingsHomeView?.filter("")
        activity.currentFocus?.clearFocus()
        androidx.core.view.WindowCompat.getInsetsController(activity.window, scroll).hide(androidx.core.view.WindowInsetsCompat.Type.ime())
        bindNavigation()
        return true
    }
    val scrollPosition: Int get() = restoreY ?: scroll.scrollY
    fun restoreScroll(position: Int) {
        restoreY = position.coerceAtLeast(0)
        applyScrollRestore()
    }
    private fun applyScrollRestore() {
        if (pendingReads != 0 || vocabularyPending) return
        val y = restoreY ?: return
        scroll.post {
            if (!disposed && restoreY == y && !scroll.isLayoutRequested && !content.isLayoutRequested && scroll.height > 0) {
                scroll.scrollTo(0, y)
                restoreY = null
            }
        }
    }

    fun setBottomClearance(px: Int) {
        scroll.setPadding(0, activity.dp(56), 0, px.coerceAtLeast(0))
    }
    fun dispose() {
        disposed = true
        cancelVocabularyRead()
        inputView?.close(); inputView = null
        shizukuView?.close(); shizukuView = null
        scope.close()
        accountView?.close(); accountView = null
        channelForm?.close(); channelForm = null
        localModelsView?.close(); localModelsView = null
        advancedView?.close(); advancedView = null
        speechView?.close(); speechView = null
        marketView?.close(); marketView = null
        recordingCard?.close(); recordingCard = null
        dialog?.setOnDismissListener(null)
        dialog?.dismiss(); dialog = null
        modalChanged(false)
    }
    private fun line(value: String, strong: Boolean = false) {
        content.addView(MainUiViews.text(activity, value, if (strong) 17f else 14f,
            if (strong) theme.text else theme.secondaryText, strong),
            LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun card(title: String, subtitle: String = "", onTap: (() -> Unit)? = null) {
        val row = MainProductRow(activity, theme).apply { bind(title, subtitle, onClick = onTap) }
        content.addView(row, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun action(label: String, onClick: () -> Unit) {
        content.addView(MainUiViews.action(activity, label, theme, false, onClick),
            LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun unavailable(zh: String, en: String) { line(t(zh, en)) }
    private fun <T> load(command: String, args: JSONObject = JSONObject(), decode: (Any) -> T,
                         target: LinearLayout = content, result: (T) -> Unit) {
        if (command !in capabilities.commands) {
            target.addView(MainUiViews.text(activity, t("此功能尚在原生迁移中，未执行操作。", "This feature is still being ported; no operation was performed."), 14f, theme.secondaryText))
            return
        }
        val loading = MainUiViews.text(activity, t("正在读取…", "Loading…"), 14f, theme.secondaryText)
        target.addView(loading)
        val epoch = viewEpoch
        pendingReads++
        gateway.invoke(scope, command, args, decode) { reply ->
            if (disposed || epoch != viewEpoch) return@invoke
            target.removeView(loading)
            reply.fold(onSuccess = result, onFailure = {
                target.addView(MainUiViews.text(activity, t("读取失败，请重试。", "Could not load. Please retry."), 14f, theme.secondaryText))
                target.addView(MainUiViews.action(activity, t("重新读取", "Retry"), theme, false) { render() })
            })
            pendingReads--
            applyScrollRestore()
        }
    }
    private fun render() {
        if (disposed || hasModal) return
        // Reconciliation may replace a complex form, but must not reset the user's scroll.
        restoreY = scrollPosition
        // Reject results from previous retries, not only results from previous routes.
        viewEpoch++
        cancelVocabularyRead()
        mutationUncertain = false
        pendingReads = 0
        recordingCard?.close(); recordingCard = null
        content.removeAllViews()
        settingsHomeView = null
        inputView?.close(); inputView = null
        shizukuView?.close(); shizukuView = null
        overlayStatus = null
        accountView?.close(); accountView = null
        channelForm?.close(); channelForm = null
        localModelsView?.close(); localModelsView = null
        advancedView?.close(); advancedView = null
        speechView?.close(); speechView = null
        marketView?.close(); marketView = null
        val route = settingsRoute
        largeTitle = MainUiViews.heading(activity, route?.let { settingsTitle(it.page) } ?: title(), theme).also {
            content.addView(it, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(20) })
        }
        bindNavigation()
        if (uncertainMutation) line(t("离开前的保存可能已经执行。本页已重新读取数据，请核对后再操作，不会自动重试。", "A save from the previous screen may already have completed. Data has been reloaded; check before acting. It will not be retried automatically."))
        when (destination) {
            MainDestination.OVERVIEW -> overview()
            MainDestination.HISTORY -> history()
            MainDestination.VOCABULARY -> vocabulary()
            MainDestination.SETTINGS -> settings()
            MainDestination.STYLE -> styles()
        }
    }
    fun refreshInstalledPresentation() { marketView?.refreshInstalledPresentation() }
    private fun title(): String = when (destination) {
        MainDestination.OVERVIEW -> t("概览", "Overview")
        MainDestination.HISTORY -> t("历史记录", "History")
        MainDestination.VOCABULARY -> t("词典", "Vocabulary")
        MainDestination.SETTINGS -> t("设置", "Settings")
        MainDestination.STYLE -> when (section) {
            StyleSection.MY_STYLES -> t("风格", "Styles")
            StyleSection.MARKETPLACE -> t("风格市场", "Marketplace")
            StyleSection.TRANSLATION -> t("翻译目标", "Translation")
        }
    }
    private fun overview() {
        val dashboard = NativeOverviewView(activity,
            onHistory = { navigate(MainDestination.HISTORY) }, onRecent = ::historyDetail, theme = theme)
        content.addView(dashboard, LinearLayout.LayoutParams(-1, -2))
        val today = LocalDate.now()
        load("get_activity_stats", decode = { NativeScreenData.overviewActivity(it, today) },
            target = dashboard.activityStatus, result = dashboard::bindActivity)
        load("get_history_count", decode = NativeScreenData::retainedCount,
            target = dashboard.retainedStatus, result = dashboard::bindRetained)
        val paged = "get_history_page" in capabilities.commands
        val recentCommand = if (paged) "get_history_page" else "get_history"
        val recentArgs = if (paged) JSONObject().put("offset", 0).put("limit", 3) else JSONObject()
        load(recentCommand, recentArgs, decode = { value ->
            (if (paged) NativeScreenData.historyPage(value) else NativeScreenData.history(value)).items.take(3)
        }, target = dashboard.recentStatus, result = dashboard::bindRecent)
        // Android retains its explicit in-app recording flow below the statistics, unlike iOS.
        line(t("应用内录音", "In-app recording"), true)
        recordingCard = MainRecordingCard(activity, recordingPort, capabilities.voice, microphoneGranted,
            onStartGesture = onRecordingStart, theme = theme).also { card ->
            content.addView(card, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        }
        card(t("悬浮球与权限", "Floating overlay & permissions"), onTap = { navigate(MainDestination.SETTINGS); openSettingsPage(NativeSettingsRoute(Page.INPUT)) })
        if (!capabilities.readyForDistribution) line(t("当前原生版本尚不能作为用户安装替换包。", "This native build is not ready to replace an installed user application."))
    }
    private fun pageSummary(total: Int, shown: Int) {
        line(t("当前显示 $shown / $total 项", "Showing $shown of $total items"))
        if (shown < total) line(t("此数据预览只展示前100项，后续分页尚未接入。", "This data preview shows the first 100 items; further paging is not yet connected."))
    }
    private fun history() {
        var loaded = 0
        var more: View? = null
        val formatting = NativeHistoryFormatting()
        val summary = MainUiViews.text(activity, "", 12f, theme.secondaryText)
        content.addView(summary, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
        val paged = "get_history_page" in capabilities.commands
        fun request(offset: Int) {
            more?.let { content.removeView(it) }; more = null
            val command = if (paged) "get_history_page" else "get_history"
            val args = if (paged) JSONObject().put("offset", offset).put("limit", 50) else JSONObject()
            val decode: (Any) -> NativeListPage<NativeHistoryRecord> = if (paged) NativeScreenData::historyPage else NativeScreenData::history
            load(command, args, decode) { page ->
                loaded = offset + page.items.size
                historyItemsShown = loaded
                summary.text = t("已显示 $loaded / ${page.total} 项", "Showing $loaded of ${page.total} items")
                if (offset == 0 && page.items.isEmpty()) line(t("暂无保留记录", "No retained records"))
                page.items.forEach { row ->
                    content.addView(NativeHistoryCard(activity, row, formatting, theme, copy) { historyDetail(row) },
                        LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
                }
                if (paged && loaded < page.total && page.items.isNotEmpty() && loaded < restoredHistoryItems) {
                    request(loaded)
                } else if (paged && loaded < page.total) {
                    val button=MainUiViews.action(activity,t("加载更多", "Load more"),theme,false){request(loaded)}
                    more=button
                    content.addView(button,LinearLayout.LayoutParams(-1,-2).apply{bottomMargin=activity.dp(12)})
                }
            }
        }
        request(0)
    }
    private fun historyDetail(row: NativeHistoryRecord) {
        if (!disposed && !hasModal && !mutationBusy) openHistoryDetail(row)
    }
    private fun vocabulary() {
        val epoch = viewEpoch
        val results = MainUiViews.column(activity)
        lateinit var showCurrent: () -> Unit
        content.addView(NativeSearchBar(activity, t("搜索词条与备注", "Search phrases and notes"), vocabularyQuery, theme) {
            if (disposed || epoch != viewEpoch) return@NativeSearchBar
            vocabularyQuery = it
            // Cancel queued work immediately; only the newest settled query gets
            // a fresh scope. A dispatched JNI read may finish but cannot publish.
            cancelVocabularyRead()
            results.removeAllViews()
            results.addView(MainUiViews.text(activity, t("正在搜索…", "Searching…"), 14f, theme.secondaryText))
            vocabularyPending = true
            vocabularySearch = Runnable { vocabularySearch = null; if (!disposed) showCurrent() }
                .also { main.postDelayed(it, 250L) }
        }, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
        val paged = "get_native_vocabulary_page" in capabilities.commands
        var legacy: NativeListPage<NativeVocabulary>? = null
        val filters = listOf("all", "learned", "manual")
        fun showFilter(index: Int) {
            if (disposed || epoch != viewEpoch) return
            cancelVocabularyRead()
            val queryScope = gateway.openScope().also { vocabularyScope = it }
            val query = vocabularyQuery.trim().take(160)
            val panel = MainUiViews.column(activity)
            results.removeAllViews()
            results.addView(panel)
            val group = MainUiViews.card(activity, theme, padding = 0).apply {
                clipToOutline = true
                visibility = View.GONE
            }
            panel.addView(group)
            var more: View? = null
            fun read(command: String, args: JSONObject = JSONObject(), decode: (Any) -> NativeListPage<NativeVocabulary>,
                     done: (NativeListPage<NativeVocabulary>) -> Unit) {
                if (queryScope.isClosed || disposed) return
                if (command !in capabilities.commands) {
                    panel.addView(MainUiViews.text(activity, t("此版本暂不支持词典读取。", "Vocabulary reads are not available in this version."), 14f, theme.secondaryText))
                    return
                }
                val loading = MainUiViews.text(activity, t("正在读取…", "Loading…"), 14f, theme.secondaryText)
                panel.addView(loading); vocabularyPending = true
                gateway.invoke(queryScope, command, args, decode) { reply ->
                    if (disposed || queryScope !== vocabularyScope || panel.parent !== results) return@invoke
                    panel.removeView(loading); vocabularyPending = false
                    reply.fold(done) {
                        panel.addView(MainUiViews.text(activity, t("读取失败，请重试。", "Could not load. Please retry."), 14f, theme.secondaryText))
                        panel.addView(MainUiViews.action(activity, t("重新读取", "Retry"), theme, false) {
                            if (!queryScope.isClosed && !disposed) showCurrent()
                        })
                    }
                    applyScrollRestore()
                }
            }
            fun append(page: NativeListPage<NativeVocabulary>, offset: Int) {
                if (panel.parent !== results) return // a newer selection owns the visible results
                val items = if (paged) page.items else page.items.filter {
                    (index == 0 || it.source == if (index == 1) NativeVocabularySource.LEARNED else NativeVocabularySource.MANUAL) &&
                        (query.isEmpty() || it.phrase.contains(query, true) || it.note.contains(query, true))
                }
                if (offset == 0 && items.isEmpty()) panel.addView(vocabularyEmpty(activity, if (index == 0)
                    t("还没有词条", "No phrases yet") else t("此分类暂无词条", "No phrases in this category"),
                    if (index == 0) t("添加常用人名与术语，便于识别。", "Add names and terms you want recognized.")
                    else t("切换来源以查看其他词条。", "Switch the source filter to see other phrases."), theme))
                items.forEach { entry ->
                    if (group.childCount > 0) group.addView(View(activity).apply {
                        setBackgroundColor(theme.outline)
                        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                    }, LinearLayout.LayoutParams(-1, activity.dp(1)).apply { marginStart = activity.dp(56) })
                    group.addView(NativeVocabularyRow(activity, entry, theme, copy) { vocabularyMenu(entry) })
                }
                if (group.childCount > 0) group.visibility = View.VISIBLE
                if (!paged && page.total > page.items.size) panel.addView(MainUiViews.text(activity,
                    t("旧宿主最多读取前 100 条，筛选仅涵盖当前预览。", "Older host: filters cover only the first 100 entries."), 13f, theme.secondaryText))
            }
            fun request(offset: Int) {
                if (disposed || panel.parent !== results) return
                more?.let { it.isEnabled = false; panel.removeView(it) }
                more = null
                read("get_native_vocabulary_page", JSONObject().put("source", filters[index]).put("offset", offset).put("limit", 50).put("query", query),
                    NativeScreenData::vocabularyPage) { page ->
                    append(page, offset)
                    val next = offset + page.items.size
                    if (panel.parent === results && page.items.isNotEmpty() && next < page.total) {
                        more = MainUiViews.action(activity, t("加载更多词条", "Load more phrases"), theme, false) { request(next) }
                            .also { panel.addView(it, LinearLayout.LayoutParams(-1, -2).apply { topMargin = activity.dp(10) }) }
                    }
                }
            }
            if (paged) request(0)
            else legacy?.let { append(it, 0); applyScrollRestore() } ?: read("list_vocab", decode = NativeScreenData::vocabulary) {
                legacy = it; append(it, 0)
            }
        }
        showCurrent = { showFilter(vocabularySelected) }
        val control = NativeSegmentedControl(activity, listOf(t("所有", "All"), t("自动添加", "Learned"), t("手动添加", "Manual")), theme) { index ->
            if (disposed || epoch != viewEpoch) return@NativeSegmentedControl
            vocabularySelected = index
            showFilter(index)
        }.apply { select(vocabularySelected, animate = false) }
        content.addView(control, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(18) })
        content.addView(results, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
        val add = MainUiViews.action(activity, t("添加词条", "Add phrase"), theme) { vocabularyEditor(null) }.apply {
            background = ripple(theme.accent, activity.dp(32f), null, theme.text)
        }
        content.addView(add, LinearLayout.LayoutParams(-2, -2).apply { gravity = android.view.Gravity.START })
        showFilter(vocabularySelected)
    }
    private fun vocabularyMenu(row: NativeVocabulary) {
        val actions = arrayOf(t("编辑", "Edit"), if (row.enabled) t("停用", "Disable") else t("启用", "Enable"), t("删除", "Delete"))
        val menu = NativeSheetDialog.Builder(activity, theme).setTitle(row.phrase).setItems(actions) { _, which ->
            when (which) {
                0 -> { dialog = null; vocabularyEditor(row) }
                1 -> { dialog = null; confirmMutation(t("更改词条状态？", "Change phrase status?"), "set_vocab_enabled", JSONObject().put("id", row.id).put("enabled", !row.enabled)) }
                2 -> { dialog = null; confirmMutation(t("删除此词条？", "Delete this phrase?"), "remove_vocab", JSONObject().put("id", row.id)) }
            }
        }.create()
        showDialog(menu)
    }
    private fun vocabularyEditor(row: NativeVocabulary?) {
        val fields = MainUiViews.column(activity, 20)
        val phrase = NativeTextField(activity, theme).apply { hint = t("词条", "Phrase"); setText(row?.phrase ?: ""); minHeight = activity.dp(48); contentDescription = hint }
        fields.addView(phrase)
        val note = NativeTextField(activity, theme).apply { hint = t("备注（可选）", "Note (optional)"); minHeight = activity.dp(48); contentDescription = hint }
        val notesSupported = row == null || "update_native_vocabulary_entry" in capabilities.commands
        note.setText(row?.note.orEmpty())
        if (notesSupported) fields.addView(note)
        val status = MainUiViews.text(activity, "", 14f, theme.danger)
        fields.addView(status)
        val editor = NativeSheetDialog.Builder(activity, theme).setTitle(if (row == null) t("添加词条", "Add phrase") else t("编辑词条", "Edit phrase"))
            .setView(fields).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        showDialog(editor)
        val submit = editor.getButton(DialogInterface.BUTTON_POSITIVE)
        val counter = MainUiViews.text(activity, "", 13f, theme.secondaryText)
        fields.addView(counter)
        var knownPhrases: Set<String>? = null
        fun validate(): Boolean {
            val text = phrase.text.toString().trim()
            val count = text.codePointCount(0, text.length)
            counter.text = "$count / 20"
            val original = row?.phrase?.trim()?.lowercase(java.util.Locale.ROOT)
            val normalized = text.lowercase(java.util.Locale.ROOT)
            val duplicate = normalized != original && knownPhrases?.contains(normalized) == true
            val valid = knownPhrases != null && text.isNotEmpty() && !text.contains('\n') && !text.contains('\r') &&
                (count <= 20 || text == row?.phrase) && !duplicate
            phrase.error = when {
                duplicate -> t("词条已存在", "Phrase already exists")
                count > 20 && text != row?.phrase -> t("最多 20 个字符", "Use at most 20 characters")
                else -> null
            }
            submit.isEnabled = valid && !mutationBusy && !mutationUncertain
            return valid
        }
        phrase.addTextChangedListener(object : android.text.TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) { validate() }
            override fun afterTextChanged(s: android.text.Editable?) = Unit
        })
        validate()
        if ("list_vocab" in capabilities.commands) gateway.invoke(scope, "list_vocab", decode = { value ->
            val entries = value as org.json.JSONArray
            (0 until entries.length()).map { entries.getJSONObject(it).getString("phrase").trim().lowercase(java.util.Locale.ROOT) }.toSet()
        }) { result ->
            if (disposed || dialog !== editor) return@invoke
            result.fold({ knownPhrases = it; validate() }, {
                status.text = t("无法核对现有词条，请关闭后重试。", "Could not check existing phrases. Close and retry.")
            })
        }
        submit.setOnClickListener {
            if (!validate()) return@setOnClickListener
            val text = phrase.text.toString().trim()
            if (text.isEmpty()) { phrase.error = t("请输入词条", "Enter a phrase"); return@setOnClickListener }
            if (text.contains('\n') || text.contains('\r') || text.toByteArray(Charsets.UTF_8).size > 512) {
                phrase.error = t("词条不能换行或超过 512 字节", "Phrase cannot contain newlines or exceed 512 bytes"); return@setOnClickListener
            }
            val noteText = note.text.toString().trim()
            if (noteText.toByteArray(Charsets.UTF_8).size > 4096) { note.error = t("备注过长", "Note is too long"); return@setOnClickListener }
            val command = if (row == null) "add_vocab" else if (notesSupported) "update_native_vocabulary_entry" else "update_vocab"
            val args = JSONObject().put("phrase", text)
            if (row != null) args.put("id", row.id)
            if (notesSupported) args.put("note", noteText)
            mutate(editor, status, command, args,
                if (row == null) ({ value: Any -> NativeScreenData.createdVocabulary(value); true }) else NativeScreenData::completedMutation)
        }
    }
    private fun confirmMutation(title: String, command: String, args: JSONObject) {
        val status = MainUiViews.text(activity, "", 14f, theme.danger).apply { setPadding(activity.dp(20), activity.dp(12), activity.dp(20), 0) }
        val confirm = NativeSheetDialog.Builder(activity, theme).setTitle(title).setView(status)
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("确认", "Confirm"), null).create()
        showDialog(confirm)
        confirm.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            mutate(confirm, status, command, args, NativeScreenData::completedMutation)
        }
    }
    private fun mutate(owner: NativeSheetDialog, status: android.widget.TextView, command: String, args: JSONObject,
                       decode: (Any) -> Boolean, afterSuccess: () -> Unit = {}) {
        if (mutationBusy || mutationUncertain || disposed || dialog !== owner || !owner.isShowing) return
        if (command !in capabilities.commands) { status.text = t("此操作尚未迁移，未保存任何更改。", "This operation is not ported; nothing was saved."); return }
        mutationBusy = true
        owner.setCancelable(false); owner.setCanceledOnTouchOutside(false)
        owner.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled = false
        owner.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled = false
        status.text = t("正在保存…", "Saving…")
        gateway.invoke(scope, command, args, decode) { result ->
            if (disposed) return@invoke
            mutationBusy = false
            result.fold(onSuccess = { dismissOwnedDialog(owner); afterSuccess(); render() }, onFailure = {
                mutationUncertain = true
                owner.setCancelable(true); owner.setCanceledOnTouchOutside(true)
                // Never replay an uncertain dispatched mutation from this dialog.
                owner.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled = false
                owner.getButton(DialogInterface.BUTTON_NEGATIVE).apply {
                    isEnabled = true
                    text = t("关闭并刷新", "Close and refresh")
                    setOnClickListener { dismissOwnedDialog(owner); render() }
                }
                status.text = t("未能确认保存。请关闭并刷新检查；本弹窗不会重复发送操作。", "Save could not be confirmed. Close and refresh to check; this dialog will not resend the operation.")
            })
        }
    }
    private fun dismissOwnedDialog(owner: NativeSheetDialog) {
        // Android posts the dismiss listener. Drop modal ownership before a synchronous render.
        if (dialog === owner) {
            dialog = null
            modalChanged(false)
        }
        owner.dismiss()
    }
    private fun showDialog(next: NativeSheetDialog) {
        dialog?.dismiss()
        dialog = next
        modalChanged(true)
        next.setOnDismissListener {
            if (dialog === next) {
                dialog = null; modalChanged(false)
                // Back/outside dismissal must reconcile just like the explicit
                // "Close and refresh" button; never leave later saves silently gated.
                if (mutationUncertain && !disposed) render()
            }
        }
        next.show()
    }
    private fun translation() {
        fun section(title: String) = MainSettingsGroup(activity, title, theme).also {
            content.addView(it, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
        }
        val targets = section(t("目标语言", "Target language"))
        val models = section(t("翻译模型", "Translation model"))
        fun bindTarget(target: String, config: NativeTranslationConfig? = null) {
            val writable = config?.writable == true && "update_setting_fields" in capabilities.commands
            val label = target.ifBlank { t("尚未设置目标语言", "No target language selected") }
            targets.addRow(MainSettingsRow(activity, label, theme = theme, glyph = SettingsGlyph.TRANSLATE,
                onClick = if (writable && target.isNotEmpty()) ({ translationPicker(checkNotNull(config)) }) else null))
            if (target.isEmpty() && writable) targets.addRow(MainSettingsRow(activity, t("选择目标语言", "Choose target language"),
                theme = theme, glyph = SettingsGlyph.TRANSLATE, onClick = { translationPicker(checkNotNull(config)) }))
            if (config != null && target.isNotEmpty() && !config.effective) {
                targets.addRow(MainSettingsRow(activity, t("目标与唯一工作语言相同，不会触发翻译", "The target matches the only working language; translation will not run"), theme = theme))
            }
            targets.footer(if (writable)
                t("当前支持一个翻译目标，可选择语言或关闭翻译。", "Choose one output language, or turn translation off.")
                else t("当前版本仅可查看目标语言。", "This version provides read-only target language settings."))
        }
        if ("get_native_translation_config" in capabilities.commands) {
            load("get_native_translation_config", decode = NativeScreenData::translationConfig, target = targets.rows) { config ->
                bindTarget(config.target, config)
            }
        } else load("get_settings_snapshot", decode = { (it as JSONObject).getJSONObject("preferences").getString("translationTargetLanguage") },
            target = targets.rows) { bindTarget(it) }
        if ("get_credentials" in capabilities.commands) {
            load("get_credentials", decode = NativeScreenData::credentials, target = models.rows) { status ->
                models.addRow(MainSettingsRow(activity, t("文字处理渠道", "Text processing channel"),
                    if (status.llmConfigured) t("已配置", "Configured") else t("尚未配置", "Not configured"),
                    subtitle = if (status.llmConfigured) t("未验证模型的目标语言支持", "Target-language support is not verified") else "", theme = theme, glyph = SettingsGlyph.WAVE))
            }
        }
        if ("get_credentials" !in capabilities.commands) models.addRow(MainSettingsRow(activity,
            t("此宿主不提供模型配置状态", "Model configuration status is not available from this host"), theme = theme))
        if ("list_channels" in capabilities.commands) models.addRow(MainSettingsRow(activity,
            t("配置文字模型", "Configure text model"), theme = theme, onClick = {
                val target = settingsRoute?.child(Page.CHANNELS) ?: NativeSettingsRoute(Page.CHANNELS)
                navigate(MainDestination.SETTINGS)
                openSettingsPage(target)
            }))
    }
    private fun translationPicker(config: NativeTranslationConfig) {
        if (disposed || isBusy || hasModal || !config.writable || "update_setting_fields" !in capabilities.commands) return
        val items = listOf(NativeLanguage("", "")) + config.catalog.distinctBy { it.name }
        val labels = items.map { it.name.ifEmpty { t("关闭翻译目标", "Clear translation target") } }.toTypedArray()
        var selected = items.indexOfFirst { it.name == config.target }
        val status = MainUiViews.text(activity, "", 14f, theme.danger).apply {
            setPadding(activity.dp(16), activity.dp(8), activity.dp(16), 0)
        }
        val picker = NativeSheetDialog.Builder(activity, theme).setTitle(t("选择目标语言", "Choose target language"))
            .setSingleChoiceItems(labels, selected) { _, index -> selected = index }
            .setView(status).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        showDialog(picker)
        picker.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val target = items.getOrNull(selected)?.name ?: return@setOnClickListener
            if (target == config.target) { picker.dismiss(); return@setOnClickListener }
            mutate(picker, status, "update_setting_fields", NativeScreenData.translationPatch(config, target),
                { reply -> NativeScreenData.translationSaved(reply, config, target) })
        }
    }
    private fun styles() {
        if (section == StyleSection.TRANSLATION) { translation(); return }
        if (section == StyleSection.MARKETPLACE && "list_native_marketplace" in capabilities.commands) {
            marketView = NativeStyleMarketView(activity, gateway, marketState, theme, openStyleDetail)
                .also { content.addView(it) }
            return
        }
        if (section != StyleSection.MY_STYLES) {
            unavailable("此分区尚未在当前宿主开放，现有数据不会被清除。", "This section is still being migrated on this host. Existing data is not cleared.")
            return
        }
        load("list_style_packs", decode = NativeScreenData::styles) { page ->
            pageSummary(page.total, page.items.size)
            val rows = page.items
            marketState.installed = rows
            if (rows.isEmpty()) line(t("暂无风格包", "No style packs"))
            rows.forEach { item ->
                val state = when {
                    item.active -> t("使用中", "In use")
                    item.enabled -> t("已启用", "Enabled")
                    else -> t("已停用", "Disabled")
                }
                val choose = if (!item.active && "activate_native_style" in capabilities.commands) ({
                    confirmStyle(t("使用此风格？", "Use this style?"), item.description, "activate_native_style", item.id)
                }) else null
                card(item.name, "${item.description} · $state", choose)
            }
        }
    }
    private fun confirmStyle(title: String, description: String, command: String, id: String) {
        val status = MainUiViews.text(activity, "", 14f, theme.secondaryText)
        val supported = command in capabilities.commands
        val dialog = NativeSheetDialog.Builder(activity, theme).setTitle(title).setMessage(description).setView(status)
            .setNegativeButton(t("关闭", "Close"), null).apply {
                if (supported) setPositiveButton(if (command == "activate_native_style") t("使用", "Use") else t("安装", "Install"), null)
            }.create()
        showDialog(dialog)
        if (supported) dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            mutate(dialog, status, command, JSONObject().put("id", id), { check(it is JSONObject && it.optString("id").isNotBlank()); true })
        }
    }
    private fun editTheme(snapshot: NativeSettingsSnapshot) {
        if (disposed || hasModal || mutationBusy) return
        val values = arrayOf("system", "light", "dark")
        val labels = arrayOf(t("跟随系统", "System"), t("浅色", "Light"), t("深色", "Dark"))
        val status = MainUiViews.text(activity, "", 14f, theme.danger)
        var choose: ((Int) -> Unit)? = null
        val owner = NativeSheetDialog.Builder(activity, theme).setTitle(t("外观主题", "Appearance theme"))
            .setSingleChoiceItems(labels, values.indexOf(snapshot.preferences.theme).coerceAtLeast(0)) { _, index -> choose?.invoke(index) }
            .setView(status).setNegativeButton(t("关闭", "Close"), null).create()
        showDialog(owner)
        choose = select@{ index ->
            if (disposed || mutationBusy || mutationUncertain || dialog !== owner) return@select
            val mode = values[index]
            val args = NativeScreenData.themePatch(snapshot, mode)
            if (args.getJSONObject("edits").length() == 0) { owner.dismiss(); return@select }
            mutationBusy = true
            owner.listView.isEnabled = false
            owner.setCancelable(false); owner.setCanceledOnTouchOutside(false)
            owner.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled = false
            status.text = t("正在保存…", "Saving…")
            gateway.invoke(scope, "update_setting_fields", args, { reply ->
                check(NativeScreenData.settingsSnapshot(reply).let { it.revision > snapshot.revision && it.preferences.theme == mode })
            }) { result ->
                if (disposed) return@invoke
                mutationBusy = false
                result.fold({
                    dismissOwnedDialog(owner)
                    onThemeChanged(mode)
                    NativeToast.show(activity, t("已自动保存", "Saved automatically"), MainUiTheme.appearance(activity, mode))
                }, {
                    mutationUncertain = true
                    owner.setCancelable(true); owner.setCanceledOnTouchOutside(true)
                    owner.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled = true
                    status.text = t("未能确认保存，请关闭后核对。不会自动重试。", "Save not confirmed. Close to check; it will not be retried automatically.")
                })
            }
        }
    }
    private fun editRetention(snapshot:NativeSettingsSnapshot) {
        if(disposed||hasModal||mutationBusy)return
        val body=MainUiViews.column(activity,20)
        body.addView(MainUiViews.text(activity,t("缩短保留期限可能移除旧记录。调试录音包含你的声音，仅在排查问题时开启。", "Shortening retention may remove older records. Debug recordings contain your voice; enable only for troubleshooting."),14f,theme.secondaryText))
        val days=NativeTextField(activity, theme).apply{
            inputType=android.text.InputType.TYPE_CLASS_NUMBER
            hint=t("保留天数（0 表示不限天数）", "Retention days (0 for no time limit)");setText(snapshot.preferences.retentionDays.toString())
        }
        body.addView(days)
        val debug=NativeSwitch(activity, theme).apply{
            text=t("保留调试录音", "Retain debug audio");isChecked=snapshot.preferences.debugAudio
        }
        body.addView(debug)
        val status=MainUiViews.text(activity,"",14f,theme.danger);body.addView(status)
        val editor=NativeSheetDialog.Builder(activity, theme).setTitle(t("记录与录音保留", "History and audio retention"))
            .setView(body).setNegativeButton(t("取消", "Cancel"),null).setPositiveButton(t("确认保存", "Confirm save"),null).create()
        showDialog(editor)
        editor.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val value=days.text.toString().trim().toIntOrNull()
            if(value==null||value<0){days.error=t("请输入非负整数", "Enter a non-negative integer");return@setOnClickListener}
            val args=NativeScreenData.retentionPatch(snapshot,value,debug.isChecked)
            if(args.getJSONObject("edits").length()==0){editor.dismiss();return@setOnClickListener}
            mutate(editor,status,"update_setting_fields",args, { reply ->
                check(NativeScreenData.settingsSnapshot(reply).revision > snapshot.revision) { "Settings save revision did not advance" }; true
            })
        }
    }
    fun refreshPlatformStatus() {
        if (disposed) return
        advancedView?.refreshPlatformStatus()
        inputView?.refreshPlatformStatus()
        shizukuView?.refreshPlatformStatus()
        overlayStatus?.bindValue(when {
            !android.provider.Settings.canDrawOverlays(activity) -> t("需要在系统设置允许显示在其他应用上层", "Allow display over other apps in system settings")
            !NativeRuntime.canRunOverlay() -> t("此构建或宿主尚未开放悬浮球", "Overlay is not enabled by this build or host")
            OpenLessOverlayService.isOverlayVisible() -> t("悬浮球已显示", "Overlay visible")
            else -> t("悬浮球未显示", "Overlay hidden")
        })
    }
    private fun overlayModeLabel(mode: String) = when (mode) {
        "always" -> t("始终显示", "Always")
        "never" -> t("关闭", "Off")
        else -> t("仅在后台", "Background only")
    }
    private fun editOverlayMode(snapshot: NativeSettingsSnapshot) {
        val modes = arrayOf("always", "background", "never")
        val status = MainUiViews.text(activity, "", 14f, theme.danger)
        var selected = modes.indexOf(snapshot.preferences.overlayMode).coerceAtLeast(0)
        val editor = NativeSheetDialog.Builder(activity, theme).setTitle(t("悬浮球显示模式", "Overlay display mode"))
            .setSingleChoiceItems(modes.map(::overlayModeLabel).toTypedArray(), selected) { _, index -> selected = index }
            .setView(status).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        showDialog(editor)
        editor.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val mode = modes[selected]
            mutate(editor, status, "update_setting_fields", NativeScreenData.overlayPatch(snapshot, mode),
                { reply -> check(NativeScreenData.settingsSnapshot(reply).let { it.revision >= snapshot.revision && it.preferences.overlayMode == mode }); true },
                afterSuccess = { (activity.application as? OpenLessApplication)?.reconcileOverlay() })
        }
    }

    private fun editOverlayActivation(snapshot: NativeSettingsSnapshot) {
        val modes = arrayOf("tap", "long_press")
        var selected = modes.indexOf(snapshot.preferences.overlayActivation).coerceAtLeast(0)
        val status = MainUiViews.text(activity, "", 14f, theme.danger)
        val dialog = NativeSheetDialog.Builder(activity, theme).setTitle(t("启动录音手势", "Recording gesture"))
            .setSingleChoiceItems(arrayOf(t("点按", "Tap"), t("长按", "Long press")), selected) { _, index -> selected = index }
            .setView(status).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        showDialog(dialog)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val mode = modes[selected]
            val args = JSONObject().put("expectedRevision", snapshot.revision)
                .put("edits", JSONObject().put("/androidOverlayActivationMode", mode))
            mutate(dialog, status, "update_setting_fields", args, { reply ->
                check(NativeScreenData.settingsSnapshot(reply).preferences.overlayActivation == mode); true
            })
        }
    }
    private fun editOverlaySize(snapshot: NativeSettingsSnapshot) {
        val form = MainUiViews.column(activity, 16)
        val status = MainUiViews.text(activity, "${snapshot.preferences.overlaySize} dp", 16f, theme.secondaryText)
        val scale = NativeSlider(activity, theme).apply {
            max = 72; progress = snapshot.preferences.overlaySize - 48
            contentDescription = t("悬浮球尺寸", "Overlay size")
            minimumHeight = activity.dp(48)
            setOnSeekBarChangeListener(object : android.widget.SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(bar: android.widget.SeekBar?, progress: Int, fromUser: Boolean) { status.text = "${48 + progress} dp" }
                override fun onStartTrackingTouch(bar: android.widget.SeekBar?) = Unit
                override fun onStopTrackingTouch(bar: android.widget.SeekBar?) = Unit
            })
        }
        form.addView(status); form.addView(scale)
        val dialog = NativeSheetDialog.Builder(activity, theme).setTitle(t("悬浮球尺寸", "Overlay size"))
            .setView(form).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        showDialog(dialog)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val size = 48 + scale.progress
            scale.isEnabled = false
            val args = JSONObject().put("expectedRevision", snapshot.revision).put("edits", JSONObject().put("/androidOverlaySizeDp", size))
            mutate(dialog, status, "update_setting_fields", args, { reply ->
                check(NativeScreenData.settingsSnapshot(reply).preferences.overlaySize == size); true
            }, afterSuccess = {
                if (NativeRuntime.canRunOverlay() && OpenLessOverlayService.isOverlayVisible()) runCatching {
                    activity.startService(Intent(activity, OpenLessOverlayService::class.java).setAction(OpenLessOverlayService.ACTION_REFRESH_LAYOUT))
                }
            })
        }
    }

    private fun aboutSettings() {
        val group = MainSettingsGroup(activity, t("应用信息与帮助", "App information and help"), theme)
        content.addView(group, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
        group.addRow(MainSettingsRow(activity, t("应用版本", "App version"), com.openless.app.BuildConfig.VERSION_NAME,
            theme = theme, glyph = SettingsGlyph.INFO))
        fun link(title: String, url: String, glyph: SettingsGlyph) {
            group.addRow(MainSettingsRow(activity, title, theme = theme, glyph = glyph, onClick = {
                if (!disposed) runCatching { activity.startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url))) }
                    .onFailure { NativeToast.show(activity, t("无法打开浏览器", "Could not open browser"), theme) }
            }))
        }
        link(t("帮助中心", "Help center"), "https://openless.top", SettingsGlyph.INFO)
        link(t("版本说明", "Release notes"), "https://github.com/Open-Less/openless/releases", SettingsGlyph.INFO)
        link(t("开源许可", "Open-source license"), "https://github.com/Open-Less/openless/blob/beta/LICENSE", SettingsGlyph.SHIELD)
        group.footer(t("帮助与许可链接在系统浏览器中打开。此页面不会检查更新、上传数据或申请权限。",
            "Links open in your browser. This page does not check for updates, upload data or request permission."))
    }
    private fun settingsTitle(page: Page): String = when (page) {
        Page.APPEARANCE -> t("界面外观", "Appearance")
        Page.PRIVACY -> t("历史与隐私", "History and privacy")
        Page.CHANNELS -> t("语音与大模型", "Speech and language models")
        Page.INPUT -> t("输入法与悬浮球", "Keyboard and floating overlay")
        Page.ACCOUNT -> t("账户与云同步", "Account and cloud sync")
        Page.DIAGNOSTICS -> t("高级设置", "Advanced settings")
        Page.ASR_EDITOR -> t("语音渠道配置", "Speech provider configuration")
        Page.LLM_EDITOR -> t("大模型渠道配置", "Language model configuration")
        Page.OMNI_EDITOR -> t("多模态音频模型", "Multimodal audio model")
        Page.LOCAL_MODELS -> t("本地语音模型", "Local speech models")
        Page.TRANSLATION -> t("翻译", "Translation")
        Page.SHIZUKU -> t("Shizuku 状态与恢复", "Shizuku status and recovery")
        Page.ABOUT -> t("关于 OpenLess", "About OpenLess")
    }
    private fun settings() {
        fun group(zh: String, en: String) = MainSettingsGroup(activity, t(zh, en), theme).also {
            content.addView(it, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
        }
        fun row(group: MainSettingsGroup, title: String, value: String = "", subtitle: String = "",
                icon: Int = android.R.drawable.ic_menu_preferences, requiresSave: Boolean = false,
                onTap: (() -> Unit)? = null) {
            val glyph = when (settingsRoute?.page) {
                Page.APPEARANCE -> SettingsGlyph.APPEARANCE
                Page.PRIVACY -> SettingsGlyph.SHIELD
                Page.INPUT -> SettingsGlyph.SLIDERS
                else -> SettingsGlyph.WAVE
            }
            val writable = !requiresSave || "update_setting_fields" in capabilities.commands
            val detail = if (writable) subtitle else listOf(subtitle, t("此版本仅支持查看", "Read-only in this version")).filter { it.isNotEmpty() }.joinToString(" · ")
            group.addRow(MainSettingsRow(activity, title, value, detail, icon, theme, glyph = glyph, onClick = onTap?.takeIf { writable }))
        }
        val page = settingsRoute?.page
        if (page == null) {
            val home = NativeSettingsHomeView(activity, theme) { if (!disposed) openSettingsPage(it) }
            settingsHomeView = home
            content.addView(home, LinearLayout.LayoutParams(-1, -2))
            home.filter(settingsHomeState.query)
            accountFlow?.account?.let(home::bindAccount)
            if ("get_native_account_status" in capabilities.commands) gateway.invoke(scope, "get_native_account_status", decode = { (it as JSONObject).also { account -> check(account.opt("signedIn") is Boolean) } }) { reply ->
                if (!disposed && settingsHomeView === home) home.bindAccount(reply.getOrNull())
            }
            return
        }
        if (page == Page.TRANSLATION) { translation(); return }
        if (page == Page.SHIZUKU) {
            shizukuView = NativeShizukuSettingsView(activity, theme).also { content.addView(it, LinearLayout.LayoutParams(-1, -2)) }
            return
        }
        if (page == Page.ABOUT) { aboutSettings(); return }
        if (page == Page.ACCOUNT) {
            accountView = NativeAccountSettingsView(activity, gateway, capabilities, requireNotNull(accountFlow), theme).also { content.addView(it) }
            return
        }
        if (page == Page.LOCAL_MODELS) {
            localModelsView = NativeLocalModelsView(activity, gateway, capabilities, theme).also { content.addView(it) }
            return
        }
        if (page == Page.ASR_EDITOR || page == Page.LLM_EDITOR || page == Page.OMNI_EDITOR) {
            val kind = when (page) { Page.ASR_EDITOR -> "asr"; Page.OMNI_EDITOR -> "omni"; else -> "llm" }
            channelForm = NativeChannelEditorView(activity, gateway, capabilities, kind, settingsRoute?.channelId, theme) {
                openSettingsPage(settingsRoute?.parent ?: NativeSettingsRoute(Page.CHANNELS))
            }.also { content.addView(it) }
            return
        }
        if (page == Page.APPEARANCE || page == Page.PRIVACY) {
            val section = if (page == Page.APPEARANCE) group("显示", "Display") else group("记录保留", "Retention")
            load("get_settings_snapshot", decode = NativeScreenData::settingsSnapshot, target = section.rows) { snapshot ->
                val prefs = snapshot.preferences
                val themeName = when (prefs.theme) {
                    "system" -> t("跟随系统", "System")
                    "light" -> t("浅色", "Light")
                    "dark" -> t("深色", "Dark")
                    else -> t("未确认", "Not confirmed")
                }
                if (page == Page.APPEARANCE) {
                    row(section, t("外观主题", "Appearance theme"), themeName, requiresSave = true) { editTheme(snapshot) }
                    row(section, t("界面语言", "Interface language"), t("简体中文", "English"))
                } else {
                    row(section, t("历史保留天数", "History retention days"), settingsWords.retention(prefs.retentionDays), icon = android.R.drawable.ic_menu_recent_history, requiresSave = true) { editRetention(snapshot) }
                    row(section, t("保留调试录音", "Retain debug audio"), if (prefs.debugAudio) t("开", "On") else t("关", "Off"), icon = android.R.drawable.ic_lock_lock, requiresSave = true) { editRetention(snapshot) }
                }
            }
            section.footer(if (page == Page.APPEARANCE)
                t("选择应用界面的颜色，或跟随系统主题。界面语言跟随系统，当前支持简体中文与 English。", "Choose app colors or follow the system theme. Interface language follows the system; Simplified Chinese and English are available.")
                else t("缩短保留期限可能清理旧记录。调试录音包含声音，仅在排查问题时开启。", "Shorter retention may remove older records. Debug recordings contain audio; enable them only for troubleshooting."))
            return
        }
        if (page == Page.CHANNELS) {
            speechView = NativeSpeechSettingsView(activity, gateway, capabilities, theme) { target, id ->
                openSettingsPage(requireNotNull(settingsRoute).child(target, id))
            }.also { content.addView(it, LinearLayout.LayoutParams(-1, -2)) }
            return
        }
        if (page == Page.DIAGNOSTICS) {
            advancedView = NativeAdvancedSettingsView(activity, gateway, capabilities, theme) { target ->
                openSettingsPage(requireNotNull(settingsRoute).child(target))
            }.also { content.addView(it) }
            return
        }
        val input = NativeInputSettingsView(activity, theme) {
            openSettingsPage(requireNotNull(settingsRoute).child(Page.SHIZUKU))
        }.also { inputView = it; content.addView(it, LinearLayout.LayoutParams(-1, -2)) }
        val overlay = input.overlay
        overlayStatus = MainSettingsRow(activity, t("显示状态", "Display status"), theme = theme, glyph = SettingsGlyph.SLIDERS).also(overlay::addRow)
        refreshPlatformStatus()
        load("get_settings_snapshot", decode = NativeScreenData::settingsSnapshot, target = overlay.rows) { snapshot ->
            val enabled = snapshot.preferences.overlayMode != "never"
            val toggle = NativeSwitch(activity, theme).apply {
                text = t("启用悬浮球", "Enable floating overlay")
                isChecked = enabled
                isEnabled = "update_setting_fields" in capabilities.commands
            }
            overlay.addControl(toggle)
            toggle.setOnCheckedChangeListener { _, checked ->
                if (disposed || mutationBusy || checked == enabled) return@setOnCheckedChangeListener
                val mode = if (checked) "background" else "never"
                mutationBusy = true
                toggle.isEnabled = false
                gateway.invoke(scope, "update_setting_fields", NativeScreenData.overlayPatch(snapshot, mode), { raw ->
                    val saved = NativeScreenData.settingsSnapshot(raw)
                    check(saved.preferences.overlayMode == mode && saved.revision >= snapshot.revision)
                    saved
                }) { reply ->
                    if (disposed) return@invoke
                    mutationBusy = false
                    if (reply.isSuccess) (activity.application as? OpenLessApplication)?.reconcileOverlay()
                    else NativeToast.show(activity, t("未能确认保存，正在重新读取。", "Save was not confirmed. Reloading status."), theme)
                    render()
                }
            }
            row(overlay, t("显示模式", "Display mode"), overlayModeLabel(snapshot.preferences.overlayMode), requiresSave = true) { editOverlayMode(snapshot) }
            row(overlay, t("启动录音手势", "Recording gesture"),
                if (snapshot.preferences.overlayActivation == "long_press") t("长按", "Long press") else t("点按", "Tap"), requiresSave = true) { editOverlayActivation(snapshot) }
            row(overlay, t("悬浮球尺寸", "Overlay size"), "${snapshot.preferences.overlaySize} dp", requiresSave = true) { editOverlaySize(snapshot) }
        }
        overlay.footer(t("显示模式与权限相互独立。启用后仍需系统悬浮窗权限；未授权时不会自动开启。",
            "Display preferences do not grant overlay permission. Enable it separately in Android settings."))

    }
}
