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
    private val edit: (NativeVocabulary?) -> Unit, private val changed: () -> Unit,
    private val externallyBlocked: () -> Boolean = { false }
) : LinearLayout(activity) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val handler = Handler(Looper.getMainLooper())
    private var scope: NativeCommandQueue.Scope? = null
    private var mutationScope: NativeCommandQueue.Scope? = null
    private var debounce: Runnable? = null
    private var closed = false
    private var loading = false
    private var replacing = false
    private var complete = false
    private var failed = false
    private var offset = 0
    private var total = 0
    private var clearRequested = false
    private var suppressInput = false
    private var sheet: NativeSheetDialog? = null
    var busy = false
        private set
    val hasModal get() = sheet?.isShowing == true
    val selecting get() = state.selecting
    val isLoading get() = loading
    val canSelectAll get() = selecting && complete && !loading && !busy && !failed && entries.isNotEmpty()
    private val entries = linkedMapOf<String, NativeVocabulary>()
    private val rows = linkedMapOf<String, NativeVocabularyRow>()
    private val slots = linkedMapOf<String, LinearLayout>()
    private var reconcileScope: NativeCommandQueue.Scope? = null
    private var search: View? = null
    private var filters: NativeSegmentedControl? = null
    private val list = MainUiViews.card(activity, theme, 0).apply { clipToOutline = true }
    private val removal = NativeRowRemovalAnimator(list)
    private val reconcile = Runnable { reconcileSnapshot() }
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText)
    private val empty = vocabularyEmpty(activity, t("还没有词条", "No phrases yet"),
        t("添加常用人名与术语，便于识别。", "Add names and terms you want recognized."), theme)
    private val more = MainUiViews.action(activity, t("加载更多词条", "Load more phrases"), theme, false) { request() }
    private val retry = MainUiViews.action(activity, t("重新读取", "Retry"), theme, false) { reload() }
    private val count = MainUiViews.text(activity, "", 15f, theme.text, true).apply {
        gravity = Gravity.CENTER; minimumHeight = activity.dp(48)
        background = dockGlass(activity, theme)
    }
    private val copySelected = NativeGlyphButton(activity, SettingsGlyph.COPY, t("复制所选", "Copy selected"), theme) { copySelection() }
    private val delete = NativeGlyphButton(activity, SettingsGlyph.TRASH, t("删除所选", "Delete selected"), theme, theme.danger) { confirmDelete() }
    val selectionBar = LinearLayout(activity).apply {
        orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
        setPadding(0, activity.dp(2), 0, activity.dp(2))
        minimumHeight = activity.dp(52)
        addView(copySelected, LayoutParams(activity.dp(48), activity.dp(48)).apply { marginEnd = activity.dp(10) })
        addView(count, LayoutParams(0, -2, 1f))
        addView(delete, LayoutParams(activity.dp(48), activity.dp(48)).apply { marginStart = activity.dp(10) })
    }
    init {
        orientation = VERTICAL
        addView(NativeSearchBar(activity, t("搜索词条", "Search phrases"), state.query, theme) { query ->
            if (!closed && !busy && !suppressInput) {
                clearRequested = false
                state.query = query; state.selected.clear()
                cancelRead(); loading = true; complete = false; failed = false
                replacing = true; update()
                debounce = Runnable { debounce = null; reload() }.also { handler.postDelayed(it, 250) }
            }
        }.also { search = it }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
        addView(NativeSegmentedControl(activity, listOf(t("全部", "All"), t("自动", "Learned"), t("手动", "Manual")), theme) { index ->
            if (!closed && !busy && !suppressInput) { clearRequested = false; state.source = index; state.selected.clear(); reload() }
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
        reconcileScope?.close(); reconcileScope = null
        handler.removeCallbacks(reconcile)
    }
    private fun reload() {
        if (closed || busy) return
        cancelRead()
        scope = gateway.openScope()
        loading = false; complete = false; failed = false; offset = 0; total = 0
        replacing = true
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
                if (replacing) {
                    beginContentTransition(list)
                    entries.clear(); rows.clear(); slots.clear(); list.removeAllViews()
                    replacing = false
                }
                total = page.total; offset += page.items.size
                page.items.forEach(::bindRow)
                updateDividers()
                complete = !paged || offset >= total || page.items.isEmpty()
                if (complete) state.selected.retainAll(entries.keys)
                update()
                if (state.selecting && !complete) request() // Select-all covers the complete current filter.
                if (complete && clearRequested) {
                    clearRequested = false
                    if (entries.isEmpty()) {
                        exitSelection(); NativeToast.show(activity, t("词库已为空", "Vocabulary is already empty"), theme)
                    } else {
                        state.selected.addAll(entries.keys); update(); confirmDelete(clearAll = true)
                    }
                }
            }, { failed = true; update() })
        }
    }
    private fun bindRow(entry: NativeVocabulary) {
        entries[entry.id] = entry
        val existing = rows[entry.id]
        if (existing != null) { existing.bindEntry(entry); return }
        val row = NativeVocabularyRow(activity, entry, theme, copy) {
            if (!closed && !busy && !hasModal && !loading && !replacing) {
                val current = entries[entry.id] ?: return@NativeVocabularyRow
                if (state.selecting) {
                    if (!state.selected.add(entry.id)) state.selected.remove(entry.id)
                    update()
                } else edit(current)
            }
        }
        val slot = MainUiViews.column(activity).apply { clipChildren = true; addView(row, LayoutParams(-1, -2)) }
        rows[entry.id] = row; slots[entry.id] = slot
        list.addView(slot, LayoutParams(-1, -2))
    }
    private fun updateDividers() {
        val last = rows.keys.lastOrNull()
        rows.forEach { (id, row) -> row.dividerVisible = id != last }
    }
    /** Only positively acknowledged IDs take this path. No query, title, search field or survivor row is rebuilt. */
    fun removeConfirmed(ids: Collection<String>, done: () -> Unit = {}) {
        if (closed) return
        busy = true; update()
        removal.remove(ids.mapNotNull(slots::get)) {
            if (closed) return@remove
            ids.forEach { id -> entries.remove(id); rows.remove(id); slots.remove(id); state.selected.remove(id) }
            total = (total - ids.size).coerceAtLeast(0); offset = entries.size
            busy = false; updateDividers(); update(); done()
            invalidateData()
        }
    }
    /** Events are read-only invalidations. A source-bound diff replaces the Activity's old full-page refresh. */
    fun invalidateData() {
        if (closed) return
        handler.removeCallbacks(reconcile); handler.postDelayed(reconcile, 120L)
    }
    private fun reconcileSnapshot() {
        if (closed || busy || hasModal || externallyBlocked() || loading || debounce != null || reconcileScope != null) return
        val paged = "get_native_vocabulary_page" in caps.commands
        val command = if (paged) "get_native_vocabulary_page" else "list_vocab"
        if (command !in caps.commands) return
        val query = state.query.trim().take(160)
        val sourceIndex = state.source
        val owner = gateway.openScope().also { reconcileScope = it }
        val collected = linkedMapOf<String, NativeVocabulary>()
        fun read(start: Int) {
            if (closed || owner.isClosed) return
            val args = if (paged) JSONObject().put("offset", start).put("limit", 100).put("query", query)
                .put("source", listOf("all", "learned", "manual")[sourceIndex]) else JSONObject()
            gateway.invoke(owner, command, args, decode = { value ->
                if (paged) NativeScreenData.vocabularyPage(value) else {
                    val array = value as org.json.JSONArray
                    val all = (0 until array.length()).chunked(100).flatMap { indices ->
                        NativeScreenData.vocabulary(org.json.JSONArray().apply { indices.forEach { put(array.getJSONObject(it)) } }).items
                    }.filter { (sourceIndex == 0 || it.source == if (sourceIndex == 1) NativeVocabularySource.LEARNED else NativeVocabularySource.MANUAL) &&
                        (query.isEmpty() || it.phrase.contains(query, true) || it.note.contains(query, true)) }
                    NativeListPage(all.size, all)
                }
            }) { reply ->
                if (closed || owner !== reconcileScope) return@invoke
                if (busy || hasModal || externallyBlocked() || loading || state.query.trim() != query || state.source != sourceIndex) {
                    owner.close(); reconcileScope = null; return@invoke
                }
                reply.fold({ page ->
                    page.items.forEach { collected[it.id] = it }
                    val next = start + page.items.size
                    if (paged && page.items.isNotEmpty() && next < page.total) read(next)
                    else {
                        owner.close(); reconcileScope = null
                        val removed = entries.keys.filter { it !in collected }
                        fun applySnapshot() {
                            collected.values.forEach(::bindRow)
                            collected.keys.forEachIndexed { index, id ->
                                val slot = slots.getValue(id)
                                if (list.indexOfChild(slot) != index) { list.removeView(slot); list.addView(slot, index) }
                            }
                            // Keep maps in the confirmed source order without replacing surviving Views.
                            val orderedRows = collected.keys.associateWith { rows.getValue(it) }
                            val orderedSlots = collected.keys.associateWith { slots.getValue(it) }
                            rows.clear(); rows.putAll(orderedRows); slots.clear(); slots.putAll(orderedSlots)
                            entries.clear(); entries.putAll(collected)
                            total = page.total; offset = collected.size; complete = true; failed = false
                            state.selected.retainAll(entries.keys); updateDividers(); update()
                        }
                        if (removed.isEmpty()) applySnapshot() else removeConfirmed(removed, ::applySnapshot)
                    }
                }, { owner.close(); reconcileScope = null /* Keep confirmed visible data on a failed background read. */ })
            }
        }
        read(0)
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
        copySelected.isEnabled = canSelectAll && state.selected.isNotEmpty()
        delete.isEnabled = canSelectAll && state.selected.isNotEmpty() && "remove_vocab" in caps.commands
        rows.forEach { (id, row) -> row.bindSelection(state.selecting, id in state.selected); row.isEnabled = !busy && !loading && !replacing }
        changed()
    }
    fun showMore(anchor: View? = null) {
        if (closed || busy || hasModal) return
        val owner = NativeSheetDialog.Builder(activity, theme).asMenu(anchor, setOf(1))
            .setItems(arrayOf(t("选择词条", "Select phrases"), t("清空", "Clear vocabulary"))) { _, index ->
                sheet = null // The closing menu is inert; the selected action may own a new sheet.
                if (index == 0) enterSelection() else prepareClear()
            }.create()
        sheet = owner
        owner.setOnDismissListener { if (sheet === owner) sheet = null; if (!closed) changed() }
        owner.show(); changed()
    }
    private fun copySelection() {
        if (!copySelected.isEnabled || closed || busy) return
        val text = state.selected.mapNotNull { entries[it]?.phrase }.joinToString("\n")
        if (text.toByteArray(Charsets.UTF_8).size > 512000) {
            NativeToast.show(activity, t("所选文本过长，请减少选择", "Selection is too large; select fewer phrases"), theme); return
        }
        val copied = runCatching {
            (activity.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager)
                .setPrimaryClip(android.content.ClipData.newPlainText("OpenLess", text))
        }.isSuccess
        NativeToast.show(activity, if (copied) t("已复制所选词条", "Selected phrases copied") else t("无法复制，请重试", "Could not copy; retry"), theme)
    }
    private fun prepareClear() {
        if (closed || busy || "remove_vocab" !in caps.commands) {
            if (!closed) NativeToast.show(activity, t("当前版本无法清空词库", "Clearing vocabulary is unavailable in this version"), theme)
            return
        }
        suppressInput = true
        state.query = ""; state.source = 0; state.selected.clear(); state.selecting = true
        ((search as? android.view.ViewGroup)?.getChildAt(0) as? NativeTextField)?.setText("")
        filters?.select(0, animate = false)
        suppressInput = false
        clearRequested = true
        reload() // Always collect the complete unfiltered vocabulary, never only the visible search results.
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
        clearRequested = false
        state.selecting = false; state.selected.clear(); update(); return true
    }
    private fun confirmDelete(clearAll: Boolean = false) {
        if (!delete.isEnabled || hasModal || busy) return
        val ids = state.selected.toList() // Fixed, confirmed identity set; never use row positions during deletion.
        val message = MainUiViews.text(activity, "", 14f, theme.secondaryText)
        val title = if (clearAll) t("清空全部 ${ids.size} 条词条？", "Clear all ${ids.size} phrases?") else t("删除所选 ${ids.size} 条词条？", "Delete ${ids.size} selected phrases?")
        val owner = NativeSheetDialog.Builder(activity, theme).asActionSheet().setTitle(title)
            .setMessage(if (clearAll) t("将删除整个词库，而不仅是当前筛选。此操作无法撤销。", "This deletes the whole vocabulary, not just filtered results. This cannot be undone.")
                else t("删除后无法撤销。", "This cannot be undone."))
            .setView(message).setNegativeButton(t("取消", "Cancel"), null)
            .setPositiveButton(if (clearAll) t("清空", "Clear") else t("删除", "Delete"), null).create()
        sheet = owner
        owner.setOnDismissListener { if (sheet === owner) sheet = null; if (!closed) changed() }
        if (clearAll) owner.setOnDismissListener {
            if (sheet === owner) sheet = null
            if (!closed && !busy) { state.selecting = false; state.selected.clear(); update() }
        }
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
                    mutationScope?.close(); mutationScope = null
                    owner.dismiss(); sheet = null
                    removeConfirmed(ids) {
                        state.selected.clear()
                        if (clearAll) state.selecting = false
                        update()
                        NativeToast.show(activity, t("已删除 ${ids.size} 条词条", "Deleted ${ids.size} phrases"), theme)
                    }
                    return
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
                            if (!closed) {
                                state.selected.clear(); if (clearAll) state.selecting = false
                                removeConfirmed(ids.take(index)) { update() }
                            }
                        }
                        changed()
                    }
                }
            }
            next(0)
        }
    }
    fun close() {
        closed = true; cancelRead(); removal.close(); mutationScope?.close(); mutationScope = null
        sheet?.setOnDismissListener(null); sheet?.dismiss(); sheet = null
    }
}
