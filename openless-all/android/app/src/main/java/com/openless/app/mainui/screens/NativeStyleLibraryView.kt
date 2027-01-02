package com.openless.app.mainui.screens

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.view.View
import android.widget.LinearLayout
import androidx.lifecycle.ViewModel
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** UI-only cache and route identities. Prompts/archives are never placed in instance-state Bundles. */
class NativeStyleLibraryState : ViewModel() {
    var editing = false
    var detailId: String? = null
    var contentOpen = false
    var segment = 0
    var rootScroll = 0
    var styles = emptyList<NativeStyle>()
}

/** P05 native library; all visible installed/active/enabled state comes from Core acknowledgements. */
internal class NativeStyleLibraryView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme,
    private val state: NativeStyleLibraryState, private val market: () -> Unit, private val importFile: () -> Unit,
    private val onChanged: () -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    @Volatile private var closed = false
    private var readEpoch = 0L
    private var detailEpoch = 0L
    private var ready = false
    private var uncertain = false
    private var sheet: NativeSheetDialog? = null
    private val root = MainUiViews.column(activity)
    private val list = MainUiViews.column(activity)
    private val details = MainUiViews.column(activity)
    private val notice = MainUiViews.text(activity, "", 13f, theme.secondaryText)
    private val empty = vocabularyEmpty(activity, t("还没有自定义风格", "No custom styles yet"),
        t("去风格市场挑选，或导入本地 ZIP 风格包", "Browse the marketplace or import a local ZIP style pack"), theme)
    private val retry = MainUiViews.action(activity, t("重新读取", "Retry"), theme, false) { if (!busy) readSnapshot() }
    private val cards = linkedMapOf<String, NativeStyleCard>()
    private val slots = linkedMapOf<String, LinearLayout>()
    private val removal = NativeRowRemovalAnimator(list)
    private var full: NativeInstalledStyleDetail? = null
    private var actionGroup: MainSettingsGroup? = null
    private val handler = android.os.Handler(android.os.Looper.getMainLooper())
    private var pendingRefresh = false
    private val refreshTask = Runnable {
        if (!closed && !busy && !hasModal) { pendingRefresh = false; readSnapshot(silent = true) }
    }
    private fun changed() {
        onChanged()
        if (pendingRefresh && !closed && !busy && !hasModal) {
            handler.removeCallbacks(refreshTask); handler.postDelayed(refreshTask, 120L)
        }
    }
    private val browse = MainUiViews.action(activity, t("浏览风格市场", "Browse marketplace"), theme, false) { if (!busy && !closed) market() }
    private val importEmpty = MainUiViews.action(activity, t("导入风格", "Import style"), theme, false) { requestImport() }.apply {
        isEnabled = "import_native_style_pack" in caps.commands
    }
    var busy = false
        private set
    val hasModal get() = sheet?.isShowing == true
    val editing get() = state.editing
    val showingDetail get() = state.detailId != null
    val contentOpen get() = showingDetail && state.contentOpen
    val title get() = if (contentOpen) t("风格内容", "Style content") else t("风格详情", "Style details")
    init {
        orientation = VERTICAL
        addView(notice); addView(retry)
        root.addView(list); root.addView(empty)
        root.addView(browse, LayoutParams(-1, -2).apply { topMargin = activity.dp(12) })
        root.addView(importEmpty, LayoutParams(-1, -2).apply { topMargin = activity.dp(8) })
        addView(root, LayoutParams(-1, -2)); addView(details, LayoutParams(-1, -2))
        merge(state.styles)
        readSnapshot()
        if (showingDetail) readDetail()
    }
    private fun feedback(text: String) { notice.text = text; notice.visibility = if (text.isBlank()) GONE else VISIBLE }
    private fun blocked() = busy || !ready || uncertain
    private fun bindCards() {
        state.styles.forEach { style -> cards[style.id]?.bind(style, editing, blocked(),
            "activate_native_style" in caps.commands, "remove_native_style_pack" in caps.commands) }
    }
    private fun merge(styles: List<NativeStyle>) {
        state.styles = styles
        styles.forEachIndexed { index, style ->
            if (style.id !in cards) {
                val id = style.id
                val card = NativeStyleCard(activity, theme,
                    use = { operate("activate_native_style", id) }, open = { openDetail(id) },
                    menu = { menu(id) }, remove = { confirm(t("移除此风格？", "Remove this style?")) { operate("remove_native_style_pack", id) } })
                val slot = MainUiViews.column(activity).apply { addView(card, LayoutParams(-1, -2)) }
                slots[id] = slot; cards[id] = card
                list.addView(slot, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
            }
            val slot = slots.getValue(style.id)
            if (list.indexOfChild(slot) != index) { list.removeView(slot); list.addView(slot, index) }
        }
        empty.visibility = if (styles.isEmpty()) VISIBLE else GONE
        browse.visibility = empty.visibility; importEmpty.visibility = empty.visibility
        bindCards(); root.visibility = if (showingDetail) GONE else VISIBLE
        details.visibility = if (showingDetail) VISIBLE else GONE
    }
    private fun applySnapshot(styles: List<NativeStyle>, done: () -> Unit = {}) {
        if (ready && !busy && !uncertain && styles == state.styles) { done(); return }
        val ids = styles.map { it.id }.toSet()
        val deleted = slots.keys.filter { it !in ids }
        if (deleted.isNotEmpty()) busy = true
        removal.remove(deleted.mapNotNull(slots::get)) {
            if (closed) return@remove
            deleted.forEach { cards.remove(it); slots.remove(it) }
            if (state.detailId in deleted) { state.detailId = null; state.contentOpen = false; full = null }
            ready = true; uncertain = false; busy = false
            merge(styles); renderDetailActions(); done(); changed()
        }
    }
    fun refresh() {
        if (!closed) { pendingRefresh = true; handler.removeCallbacks(refreshTask); handler.postDelayed(refreshTask, 120L) }
    }
    private fun readSnapshot(silent: Boolean = false, done: () -> Unit = {}) {
        if (closed) return
        val command = if ("get_native_styles_snapshot" in caps.commands) "get_native_styles_snapshot" else "list_style_packs"
        if (command !in caps.commands) { feedback(t("当前版本无法读取风格", "Styles are unavailable in this version")); return }
        val epoch = ++readEpoch
        if (!silent) feedback(t("正在读取…", "Loading…"))
        retry.visibility = GONE
        gateway.invoke(scope, command, decode = { value -> NativeScreenData.installedStyles(value).also { styles ->
            check(styles.map { it.id }.distinct().size == styles.size)
            check(styles.count { it.active } <= 1 && styles.none { it.active && !it.enabled })
        } }) { result ->
            if (closed || epoch != readEpoch) return@invoke
            result.fold({ styles -> feedback(""); applySnapshot(styles, done) }, {
                busy = false; uncertain = true; feedback(t("无法确认风格状态，请重新读取", "Could not confirm styles. Reload to check."))
                retry.visibility = VISIBLE; bindCards(); renderDetailActions(); changed()
            })
        }
    }
    fun toggleEditing() {
        if (closed || busy || hasModal || showingDetail) return
        state.editing = !state.editing; bindCards(); changed()
    }
    fun requestImport() {
        if (closed || busy || hasModal) return
        if ("import_native_style_pack" in caps.commands) importFile()
        else NativeToast.show(activity, t("当前版本不支持导入", "Import is unavailable in this version"), theme)
    }
    private fun current(id: String) = state.styles.firstOrNull { it.id == id }
    private fun operate(command: String, id: String, enabled: Boolean? = null) {
        if (closed || blocked() || hasModal || command !in caps.commands) return
        busy = true; readEpoch++; feedback(t("正在处理…", "Working…")); bindCards(); renderDetailActions(); changed()
        val args = JSONObject().put("id", id); if (enabled != null) args.put("enabled", enabled)
        gateway.invoke(scope, command, args, decode = { value ->
            if (command == "activate_native_style") {
                val pack = value as JSONObject; check(pack.getString("id") == id && pack.getBoolean("active")); null
            } else NativeScreenData.installedStyles(value)
        }) { result ->
            if (closed) return@invoke
            result.fold({ styles ->
                fun complete() {
                    NativeToast.show(activity, t("风格已更新", "Style updated"), theme)
                    if (command == "reset_native_style_pack" && showingDetail) readDetail()
                }
                if (styles == null) readSnapshot(silent = true, done = ::complete)
                else { feedback(""); applySnapshot(styles, ::complete) }
            }, {
                uncertain = true; feedback(t("操作结果未确认，正在核对状态，不会自动重试", "Operation not confirmed. Checking state; no automatic retry."))
                readSnapshot(silent = true)
            })
        }
    }
    private fun confirm(title: String, action: () -> Unit) {
        if (closed || blocked() || hasModal) return
        val owner = NativeSheetDialog.Builder(activity, theme).asActionSheet().setTitle(title)
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("确认", "Confirm")) { _, _ -> sheet = null; action() }.create()
        sheet = owner; owner.setOnDismissListener { if (sheet === owner) sheet = null; if (!closed) changed() }
        owner.show(); changed()
    }
    private fun menu(id: String) {
        val style = current(id) ?: return
        if (closed || blocked() || hasModal) return
        val choices = mutableListOf<Pair<String, () -> Unit>>()
        if (!style.active && "activate_native_style" in caps.commands) choices += t("使用此风格", "Use this style") to { operate("activate_native_style", id) }
        if (!style.raw && "set_native_style_enabled" in caps.commands) choices +=
            (if (style.enabled) t("停用此风格", "Disable this style") else t("启用此风格", "Enable this style")) to { operate("set_native_style_enabled", id, !style.enabled) }
        choices += t("查看详情", "View details") to { openDetail(id) }
        choices += t("复制语音提示词", "Copy prompt") to { readAndCopy(id) }
        if (style.removable && "remove_native_style_pack" in caps.commands) choices += t("移除此风格", "Remove this style") to {
            confirm(t("移除此风格？", "Remove this style?")) { operate("remove_native_style_pack", id) }
        }
        val owner = NativeSheetDialog.Builder(activity, theme).asMenu(this)
            .setItems(choices.map { it.first }.toTypedArray()) { _, index -> sheet = null; choices[index].second() }.create()
        sheet = owner; owner.setOnDismissListener { if (sheet === owner) sheet = null; if (!closed) changed() }
        owner.show(); changed()
    }
    private fun openDetail(id: String) {
        if (closed || busy || hasModal) return
        state.detailId = id; state.contentOpen = false; state.segment = 0; full = null
        beginContentTransition(this)
        root.visibility = GONE; details.visibility = VISIBLE; drawDetail(); changed(); readDetail()
    }
    fun closeDetail(): Boolean {
        if (!showingDetail || busy || hasModal) return false
        beginContentTransition(this)
        if (state.contentOpen) { state.contentOpen = false; drawDetail() }
        else { state.detailId = null; full = null; root.visibility = VISIBLE; details.visibility = GONE }
        changed(); return true
    }
    private fun readDetail() {
        val id = state.detailId ?: return
        if ("get_native_style_detail" !in caps.commands) { drawDetail(); return }
        val epoch = ++detailEpoch
        gateway.invoke(scope, "get_native_style_detail", JSONObject().put("id", id), NativeScreenData::installedStyleDetail) { reply ->
            if (closed || state.detailId != id || epoch != detailEpoch) return@invoke
            full = reply.getOrNull()?.takeIf { it.style.id == id }; drawDetail()
        }
    }
    private fun drawDetail() {
        if (!showingDetail) return
        beginContentTransition(details)
        details.removeAllViews(); actionGroup = null
        val style = current(state.detailId.orEmpty()) ?: full?.style
        if (style != null) details.addView(MainUiViews.card(activity, theme).apply {
            addView(MainUiViews.text(activity, style.name, 22f, theme.text, true))
            addView(MainUiViews.text(activity, style.description, 15f, theme.secondaryText))
        }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        val data = full
        if (state.contentOpen && data != null) {
            val body = MainUiViews.text(activity, "", 16f, theme.text).apply { setTextIsSelectable(true) }
            val bodyMotion = NativeTextTransition(body)
            fun bind() { beginContentTransition(details); bodyMotion.bind(contentText(data)); changed() }
            details.addView(NativeSegmentedControl(activity, listOf(t("语音提示词", "Prompt"), t("使用示例", "Examples")), theme) {
                state.segment = it; bind()
            }.apply { select(state.segment, animate = false) }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
            details.addView(body, LayoutParams(-1, -2)); bind()
        } else if (data != null) {
            val content = MainSettingsGroup(activity, t("内容", "Content"), theme)
            listOf(t("语音提示词", "Prompt"), t("使用示例", "Examples")).forEachIndexed { segment, label ->
                content.addRow(MainSettingsRow(activity, label, theme = theme, glyph = SettingsGlyph.SPARKLE, onClick = {
                    state.segment = segment; state.contentOpen = true; drawDetail(); changed()
                }))
            }
            details.addView(content, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
            val info = MainSettingsGroup(activity, t("风格信息", "Style information"), theme)
            listOf(t("版本", "Version") to data.style.version, t("基础模式", "Base mode") to data.style.baseMode,
                t("作者", "Author") to data.style.author).filter { it.second.isNotBlank() }.forEach { (key, value) ->
                info.addRow(MainSettingsRow(activity, key, value, theme = theme, glyph = SettingsGlyph.INFO))
            }
            details.addView(info, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
        } else {
            details.addView(MainUiViews.text(activity, t("详情暂不可用，请重试", "Details unavailable; retry"), 14f, theme.secondaryText))
            if ("get_native_style_detail" in caps.commands) details.addView(MainUiViews.action(activity, t("重新读取详情", "Retry details"), theme, false) { readDetail() })
        }
        actionGroup = MainSettingsGroup(activity, t("风格操作", "Style actions"), theme).also { details.addView(it, LayoutParams(-1, -2)) }
        renderDetailActions()
    }
    private fun renderDetailActions() {
        val group = actionGroup ?: return
        group.rows.removeAllViews()
        val style = current(state.detailId.orEmpty()) ?: return
        fun action(label: String, command: String, enabled: Boolean? = null, confirmation: Boolean = false) {
            if (command !in caps.commands) return
            group.addRow(MainSettingsRow(activity, label, theme = theme, glyph = SettingsGlyph.SPARKLE, onClick = {
                if (!blocked()) { if (confirmation) confirm(label) { operate(command, style.id, enabled) } else operate(command, style.id, enabled) }
            }).apply { isEnabled = !blocked() })
        }
        if (style.active) group.addRow(MainSettingsRow(activity, t("使用中", "In use"), theme = theme, glyph = SettingsGlyph.SPARKLE))
        else action(t("使用此风格", "Use this style"), "activate_native_style")
        if (!style.raw) action(if (style.enabled) t("停用此风格", "Disable this style") else t("启用此风格", "Enable this style"), "set_native_style_enabled", !style.enabled)
        if (style.builtin) action(t("恢复默认", "Restore default"), "reset_native_style_pack", confirmation = true)
        if (style.removable) action(t("移除此风格", "Remove this style"), "remove_native_style_pack", confirmation = true)
    }
    private fun contentText(data: NativeInstalledStyleDetail): String = if (state.segment == 0) data.prompt else data.examples.joinToString("\n\n") {
        listOf(it.title, t("原文", "Input") + ":\n" + it.input, t("结果", "Output") + ":\n" + it.output).filter(String::isNotBlank).joinToString("\n")
    }
    fun copyContent() { full?.let { copyText(contentText(it)) } }
    private fun readAndCopy(id: String) {
        if ("get_native_style_detail" !in caps.commands) return
        gateway.invoke(scope, "get_native_style_detail", JSONObject().put("id", id), { NativeScreenData.installedStyleDetail(it).also { data -> check(data.style.id == id) } }) {
            if (!closed) it.fold({ data -> copyText(data.prompt) }, { NativeToast.show(activity, t("无法读取提示词", "Could not read prompt"), theme) })
        }
    }
    private fun copyText(text: String) {
        if (text.isBlank() || text.toByteArray(Charsets.UTF_8).size > 512000) { NativeToast.show(activity, t("内容为空或过长，未复制", "Content is empty or too large to copy"), theme); return }
        val copied = runCatching { (activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("OpenLess", text)) }.isSuccess
        NativeToast.show(activity, if (copied) t("已复制内容", "Content copied") else t("复制失败", "Copy failed"), theme)
    }
    fun importArchive(uri: Uri) {
        if (closed || busy || "import_native_style_pack" !in caps.commands) return
        busy = true; readEpoch++; bindCards(); feedback(t("正在读取风格包…", "Reading style archive…")); changed()
        val context = activity.applicationContext
        Thread({
            val bytes = runCatching {
                context.contentResolver.openInputStream(uri)?.use { input ->
                    val output = java.io.ByteArrayOutputStream(); val buffer = ByteArray(8192)
                    while (true) { val count = input.read(buffer); if (count < 0) break; check(count > 0 && output.size() + count <= 4 * 1024 * 1024); output.write(buffer, 0, count) }
                    output.toByteArray().also { check(it.isNotEmpty()) }
                } ?: error("No archive stream")
            }
            activity.runOnUiThread {
                if (!closed) bytes.fold(::importBytes) {
                    busy = false; bindCards(); renderDetailActions(); changed()
                    val message = t("无法读取风格包，文件不能为空或超过 4 MiB", "Could not read archive. It must be nonempty and at most 4 MiB.")
                    feedback(message); NativeToast.show(activity, message, theme)
                }
            }
        }, "NativeStyleImport").apply { isDaemon = true }.start()
    }
    internal fun importBytes(bytes: ByteArray) {
        if (closed || "import_native_style_pack" !in caps.commands) return
        if (bytes.isEmpty() || bytes.size > 4 * 1024 * 1024) { busy = false; bindCards(); renderDetailActions(); changed(); return }
        busy = true; readEpoch++; bindCards(); changed()
        gateway.invoke(scope, "import_native_style_pack", JSONObject().put("archiveBase64", android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)), decode = {
            val response = it as JSONObject
            val id = response.getJSONObject("pack").getString("id")
            NativeScreenData.installedStyles(response.getJSONArray("styles")).also { styles -> check(styles.any { style -> style.id == id && style.removable }) }
        }) { result ->
            if (!closed) result.fold({ feedback(""); applySnapshot(it) { NativeToast.show(activity, t("风格已导入", "Style imported"), theme) } }, {
                val message = t("未确认导入结果，请核对风格列表", "Import not confirmed. Check the style list.")
                feedback(message); NativeToast.show(activity, message, theme); readSnapshot(silent = true)
            })
        }
    }
    fun close() { android.transition.TransitionManager.endTransitions(this); android.transition.TransitionManager.endTransitions(details); closed = true; handler.removeCallbacks(refreshTask); readEpoch++; detailEpoch++; scope.close(); removal.close(); sheet?.setOnDismissListener(null); sheet?.dismiss(); sheet = null }
}
