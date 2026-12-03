package com.openless.app.mainui.screens

import android.app.Activity
import android.content.DialogInterface
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Only transient UI identity; no vocabulary persistence or queued mutations in saved state. */
class NativeVocabularyState : androidx.lifecycle.ViewModel() {
    var query = ""
    var source = 0
    var selecting = false
    val selected = linkedSetOf<String>()
}

/** P02/P04. Reads are fenced per query. Batch writes stop at the first unconfirmed result. */
internal class NativeVocabularyView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme, private val state: NativeVocabularyState,
    private val edit: (NativeVocabulary?) -> Unit, private val changed: () -> Unit
) : LinearLayout(activity) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val handler = Handler(Looper.getMainLooper())
    private var scope: NativeCommandQueue.Scope? = null
    private var mutationScope: NativeCommandQueue.Scope? = null
    private var debounce: Runnable? = null
    private var closed = false
    private var loading = false
    private var complete = false
    private var failed = false
    private var offset = 0
    private var total = 0
    private var sheet: NativeSheetDialog? = null
    var busy = false
        private set
    val hasModal get() = sheet?.isShowing == true
    val selecting get() = state.selecting
    val isLoading get() = loading
    val canSelectAll get() = selecting && complete && !loading && !busy && !failed && entries.isNotEmpty()
    private val entries = linkedMapOf<String, NativeVocabulary>()
    private val rows = linkedMapOf<String, NativeVocabularyRow>()
    private var search: View? = null
    private var filters: NativeSegmentedControl? = null
    private val list = MainUiViews.card(activity, theme, 0)
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText)
    private val empty = vocabularyEmpty(activity, t("还没有词条", "No phrases yet"),
        t("添加常用人名与术语，便于识别。", "Add names and terms you want recognized."), theme)
    private val more = MainUiViews.action(activity, t("加载更多词条", "Load more phrases"), theme, false) { request() }
    private val retry = MainUiViews.action(activity, t("重新读取", "Retry"), theme, false) { reload() }
    private val count = MainUiViews.text(activity, "", 14f, theme.text, true)
    private val delete = MainUiViews.action(activity, t("删除所选", "Delete selected"), theme, false) { confirmDelete() }
    val selectionBar = LinearLayout(activity).apply {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
        setPadding(activity.dp(16), activity.dp(8), activity.dp(16), activity.dp(8))
        background = dockGlass(activity, theme)
        addView(count, LayoutParams(0, -2, 1f))
        addView(delete, LayoutParams(-2, -2))
    }
    init {
        orientation = VERTICAL
        addView(NativeSearchBar(activity, t("搜索词条与备注", "Search phrases and notes"), state.query, theme) { query ->
            if (!closed && !busy) {
                state.query = query; state.selected.clear()
                cancelRead(); loading = true; complete = false; failed = false
                entries.clear(); rows.clear(); list.removeAllViews(); update()
                debounce = Runnable { debounce = null; reload() }.also { handler.postDelayed(it, 250) }
            }
        }.also { search = it }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
        addView(NativeSegmentedControl(activity, listOf(t("全部", "All"), t("自动", "Learned"), t("手动", "Manual")), theme) { index ->
            if (!closed && !busy) { state.source = index; state.selected.clear(); reload() }
        }.apply { select(state.source, animate = false); filters = this }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(18) })
        addView(status, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(8) })
        addView(list, LayoutParams(-1, -2))
        addView(empty, LayoutParams(-1, -2))
        addView(more, LayoutParams(-1, -2)); addView(retry, LayoutParams(-1, -2))
        reload()
    }
    private fun cancelRead() {
        debounce?.let(handler::removeCallbacks); debounce = null
        scope?.close(); scope = null
    }
    private fun reload() {
        if (closed || busy) return
        cancelRead()
        scope = gateway.openScope()
        loading = false; complete = false; failed = false; offset = 0; total = 0
        entries.clear(); rows.clear(); list.removeAllViews()
        request()
    }
    private fun request() {
        val owner = scope ?: return
        if (closed || owner.isClosed || loading || busy) return
        val paged = "get_native_vocabulary_page" in caps.commands
        val command = if (paged) "get_native_vocabulary_page" else "list_vocab"
        if (command !in caps.commands) { failed = true; update(); return }
        val query = state.query.trim().take(160)
        val source = listOf("all", "learned", "manual")[state.source]
        val args = if (paged) JSONObject().put("offset", offset).put("limit", 50).put("query", query).put("source", source) else JSONObject()
        loading = true; update()
        gateway.invoke(owner, command, args, decode = { value ->
            if (paged) NativeScreenData.vocabularyPage(value) else {
                // list_vocab is the complete legacy list. Filter before rendering, not a 100-entry preview.
                val array = value as org.json.JSONArray
                val all = (0 until array.length()).chunked(100).flatMap { indices ->
                    NativeScreenData.vocabulary(org.json.JSONArray().apply { indices.forEach { put(array.getJSONObject(it)) } }).items
                }.filter { (source == "all" || it.source == if (source == "learned") NativeVocabularySource.LEARNED else NativeVocabularySource.MANUAL) &&
                    (query.isEmpty() || it.phrase.contains(query, true) || it.note.contains(query, true)) }
                NativeListPage(all.size, all)
            }
        }) { reply ->
            if (closed || owner !== scope) return@invoke
            loading = false
            reply.fold({ page ->
                total = page.total; offset += page.items.size
                page.items.forEach { entry ->
                    entries[entry.id] = entry
                    if (entry.id !in rows) {
                        val row = NativeVocabularyRow(activity, entry, theme, copy) {
                            if (!closed && !busy && !hasModal) {
                                if (state.selecting) {
                                    if (!state.selected.add(entry.id)) state.selected.remove(entry.id)
                                    update()
                                } else edit(entry)
                            }
                        }
                        rows[entry.id] = row
                        if (list.childCount > 0) list.addView(View(activity).apply { setBackgroundColor(theme.outline) }, LayoutParams(-1, activity.dp(1)))
                        list.addView(row, LayoutParams(-1, -2))
                    }
                }
                complete = !paged || offset >= total || page.items.isEmpty()
                if (complete) state.selected.retainAll(entries.keys)
                update()
                if (state.selecting && !complete) request() // Select-all covers the complete current filter.
            }, { failed = true; update() })
        }
    }
    private fun update() {
        fun inputEnabled(view: View) {
            view.isEnabled = !busy
            if (view is android.view.ViewGroup) for (index in 0 until view.childCount) inputEnabled(view.getChildAt(index))
        }
        search?.let(::inputEnabled); filters?.setControlsEnabled(!busy)
        status.text = when {
            busy -> t("正在删除，请稍候…", "Deleting; please wait…")
            failed -> t("读取失败，请重试。", "Could not load. Please retry.")
            loading -> t("正在读取…", "Loading…")
            else -> t("${entries.size} 条词条", "${entries.size} phrases")
        }
        list.visibility = if (entries.isEmpty()) GONE else VISIBLE
        empty.visibility = if (!loading && !failed && entries.isEmpty()) VISIBLE else GONE
        if (empty.visibility == VISIBLE) {
            val filtered = state.query.isNotBlank() || state.source != 0
            (empty.getChildAt(0) as android.widget.TextView).text = if (filtered) t("没有匹配的词条", "No matching phrases") else t("还没有词条", "No phrases yet")
            (empty.getChildAt(1) as android.widget.TextView).text = if (filtered) t("清除搜索或切换分类以查看其他词条", "Clear the search or switch source to see other phrases")
                else t("添加常用人名与术语，便于识别。", "Add names and terms you want recognized.")
        }
        more.visibility = if (!state.selecting && !complete && !loading && !failed) VISIBLE else GONE
        retry.visibility = if (failed && !busy) VISIBLE else GONE
        selectionBar.visibility = if (state.selecting) VISIBLE else GONE
        count.text = t("已选 ${state.selected.size} 项", "${state.selected.size} selected")
        delete.isEnabled = canSelectAll && state.selected.isNotEmpty() && "remove_vocab" in caps.commands
        rows.forEach { (id, row) -> row.bindSelection(state.selecting, id in state.selected); row.isEnabled = !busy }
        changed()
    }
    fun showMore() {
        if (closed || busy || hasModal) return
        val owner = NativeSheetDialog.Builder(activity, theme).setTitle(t("词典管理", "Vocabulary management"))
            .setItems(arrayOf(t("选择词条", "Select phrases"))) { _, _ -> enterSelection() }.create()
        sheet = owner
        owner.setOnDismissListener { if (sheet === owner) sheet = null; if (!closed) changed() }
        owner.show(); changed()
    }
    fun enterSelection() {
        if (closed || busy) return
        state.selecting = true
        update()
        if (!loading && !complete && !failed) request()
    }
    fun toggleAll() {
        if (!canSelectAll) return
        if (state.selected.containsAll(entries.keys)) state.selected.clear() else state.selected.addAll(entries.keys)
        update()
    }
    val allSelected get() = entries.isNotEmpty() && state.selected.containsAll(entries.keys)
    fun exitSelection(): Boolean {
        if (!state.selecting || busy || hasModal) return false
        state.selecting = false; state.selected.clear(); update(); return true
    }
    private fun confirmDelete() {
        if (!delete.isEnabled || hasModal || busy) return
        val ids = state.selected.toList() // Fixed, confirmed identity set; never use row positions during deletion.
        val message = MainUiViews.text(activity, "", 14f, theme.secondaryText)
        val owner = NativeSheetDialog.Builder(activity, theme).setTitle(t("删除所选 ${ids.size} 条词条？", "Delete ${ids.size} selected phrases?"))
            .setView(message).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("删除", "Delete"), null).create()
        sheet = owner
        owner.setOnDismissListener { if (sheet === owner) sheet = null; if (!closed) changed() }
        owner.show(); changed()
        owner.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            if (busy || closed) return@setOnClickListener
            busy = true; update()
            owner.setCancelable(false); owner.setCanceledOnTouchOutside(false)
            owner.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled = false
            owner.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled = false
            val writes = gateway.openScope().also { mutationScope = it }
            fun next(index: Int) {
                if (closed || writes.isClosed) return
                if (index == ids.size) {
                    busy = false; mutationScope?.close(); mutationScope = null
                    state.selected.clear(); owner.dismiss(); sheet = null
                    NativeToast.show(activity, t("已删除 ${ids.size} 条词条", "Deleted ${ids.size} phrases"), theme)
                    reload(); return
                }
                message.text = t("正在删除 ${index + 1} / ${ids.size}", "Deleting ${index + 1} / ${ids.size}")
                gateway.invoke(writes, "remove_vocab", JSONObject().put("id", ids[index]), NativeScreenData::completedMutation) { reply ->
                    if (closed) return@invoke
                    if (reply.isSuccess) next(index + 1) else {
                        busy = false; writes.close(); mutationScope = null
                        // Some earlier IDs may have been deleted. Do not replay any dispatched operation.
                        message.text = t("删除结果未确认，已停止。关闭后重新读取核对，不会自动重试。", "Deletion not confirmed; stopped. Close to reload and check. Nothing will be retried automatically.")
                        owner.setCancelable(true); owner.setCanceledOnTouchOutside(true)
                        owner.getButton(DialogInterface.BUTTON_NEGATIVE).apply {
                            isEnabled = true; text = t("关闭并刷新", "Close and refresh")
                            setOnClickListener { owner.dismiss() }
                        }
                        owner.setOnDismissListener {
                            if (sheet === owner) sheet = null
                            if (!closed) { state.selected.clear(); reload() }
                        }
                        changed()
                    }
                }
            }
            next(0)
        }
    }
    fun close() {
        closed = true; cancelRead(); mutationScope?.close(); mutationScope = null
        sheet?.setOnDismissListener(null); sheet?.dismiss(); sheet = null
    }
}
