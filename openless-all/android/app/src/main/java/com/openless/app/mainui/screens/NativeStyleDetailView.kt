package com.openless.app.mainui.screens

import android.content.Context
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Full-page marketplace detail. Installed identity comes from Core, never from the catalog slug. */
internal class NativeStyleDetailView(context: Context, private val gateway: NativeUiGateway,
    private val state: NativeMarketState, private val id: String, summary: NativeMarketPack?,
    private val commands: Set<String>, private val theme: MainUiTheme, close: () -> Unit
) : LinearLayout(context) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var full: NativeMarketDetail? = null
    private var summary = summary
    private var closed = false
    private var readEpoch = 0L
    private var loading = true
    private var detailFailed = false
    private var installedKnown = false
    private var uncertain = false
    private var installationNotice = false
    private val content = MainUiViews.column(context, MainUiSpace.PAGE)
    private val footer = MainUiViews.column(context, 16)
    private val status = MainUiViews.text(context, "", 14f, theme.secondaryText)
    var busy = false
        private set
    init {
        orientation = VERTICAL
        setBackgroundColor(theme.canvas)
        addView(MainUiViews.subpageHeader(context, t("市场详情", "Market details"), theme) { if (!busy) close() },
            LayoutParams(-1, -2).apply { marginStart = context.dp(16); marginEnd = context.dp(16) })
        addView(ScrollView(context).apply { addView(content) }, LayoutParams(-1, 0, 1f))
        addView(footer, LayoutParams(-1, -2))
        reload()
    }
    private fun reload() {
        val epoch = ++readEpoch
        detailFailed = false; loading = true; installedKnown = false
        redraw(); updateFooter()
        gateway.invoke(scope, "get_native_marketplace_detail", JSONObject().put("id", id), NativeScreenData::marketplaceDetail) { reply ->
            if (closed || readEpoch != epoch) return@invoke
            loading = false
            val detail = reply.getOrNull()?.takeIf { it.pack.id == id }
            if (detail == null) detailFailed = true else { full = detail; summary = detail.pack }
            redraw(); updateFooter()
        }
        refreshInstalled(epoch)
    }
    private fun refreshInstalled(epoch: Long = readEpoch) {
        val ticket = ++state.installationEpoch
        gateway.invoke(scope, "list_style_packs", decode = NativeScreenData::installedStyles) { reply ->
            if (closed || readEpoch != epoch || ticket != state.installationEpoch) return@invoke
            reply.fold({ installed ->
                state.installed = installed; installedKnown = true; state.installedKnown = true
                uncertain = false
                if (installationNotice) { status.text = ""; installationNotice = false }
            }, {
                installedKnown = false; state.installedKnown = false
                installationNotice = true
                status.text = t("无法确认安装状态，请重新读取。", "Could not confirm installation status. Reload to check.")
            })
            updateFooter()
        }
    }
    private fun card(title: String, body: String, size: Float = 16f) {
        content.addView(MainUiViews.card(context, theme).apply {
            addView(MainUiViews.text(context, title, 17f, theme.text, true))
            if (body.isNotBlank()) addView(MainUiViews.text(context, body, size, theme.secondaryText).apply { setTextIsSelectable(true) },
                LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
        }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(16) })
    }
    private fun redraw() {
        content.removeAllViews()
        summary?.let { pack ->
            card(pack.name, listOf(pack.description, marketMeta(pack, copy)).filter { it.isNotBlank() }.joinToString("\n\n"))
            val info = listOfNotNull(pack.version.takeIf { it.isNotBlank() }?.let { t("版本：$it", "Version: $it") },
                pack.baseMode.takeIf { it.isNotBlank() }?.let { t("基础模式：$it", "Base mode: $it") })
            if (info.isNotEmpty()) card(t("信息", "Information"), info.joinToString("\n"))
        }
        full?.let { detail ->
            val prompt = NativeScreenData.preview(detail.prompt, 4000)
            card(t("语音提示词", "Prompt"), if (prompt.length < detail.prompt.length) "$prompt…" else prompt.ifBlank { t("没有提示词", "No prompt") })
        }
        if (loading) content.addView(MainUiViews.text(context, t("正在读取详情…", "Loading details…"), 14f, theme.secondaryText))
        if (detailFailed) {
            content.addView(MainUiViews.text(context, t("无法读取市场详情", "Could not load market details"), 14f, theme.danger))
            content.addView(MainUiViews.action(context, t("重试详情", "Retry details"), theme, false) { if (!busy) reload() })
        }
    }
    private fun updateFooter() {
        footer.removeAllViews()
        footer.addView(status)
        status.visibility = if (status.text.isEmpty()) View.GONE else View.VISIBLE
        val installed = NativeScreenData.installedMatch(state.installed, id)
        if (!installedKnown && !loading && !busy) {
            footer.addView(MainUiViews.action(context, t("重新读取安装状态", "Reload installation status"), theme, false) { refreshInstalled() })
        }
        val command = if (installed == null) "install_native_marketplace_pack" else "activate_native_style"
        val label = when {
            busy -> t("正在处理…", "Working…")
            installed?.active == true -> t("当前使用", "Current style")
            installed != null -> t("使用此风格", "Use this style")
            else -> t("下载并安装", "Download and install")
        }
        // Activating a verified local ID never depends on the marketplace network.
        // Installation still requires a successfully decoded remote detail.
        val target = installed?.id ?: id
        if (command in commands || installed?.active == true) footer.addView(MainUiViews.action(context, label, theme) {
            if (canOperate(command, target)) operate(command, target)
        }.apply {
            isEnabled = canOperate(command, target)
            background = ripple(theme.accent, context.dp(30f), null, theme.text)
        }, LayoutParams(-1, -2))
    }
    private fun canOperate(command: String, target: String): Boolean {
        val installed = NativeScreenData.installedMatch(state.installed, id)
        return !closed && !busy && installedKnown && !uncertain && (installed != null || full != null) && installed?.active != true &&
            command in commands && command == (if (installed == null) "install_native_marketplace_pack" else "activate_native_style") &&
            target == (installed?.id ?: id)
    }
    private fun operate(command: String, target: String) {
        busy = true
        state.installationEpoch++ // Pre-mutation status reads cannot overwrite the post-install/activate result.
        status.text = ""; installationNotice = false
        updateFooter()
        gateway.invoke(scope, command, JSONObject().put("id", target), decode = { value ->
            val response = value as JSONObject
            val pack = NativeScreenData.installedStyles(org.json.JSONArray().put(response)).single()
            check(if (command == "activate_native_style") pack.id == target && pack.active else pack.id == id || pack.originPackId == id)
            pack
        }) { result ->
            if (closed) return@invoke
            busy = false
            result.fold({ pack ->
                if (pack.active) state.installed = state.installed.map { it.copy(active = false) }
                state.installed = state.installed.filterNot { it.id == pack.id } + pack
                status.text = if (command == "install_native_marketplace_pack") t("已安装", "Installed") else t("已切换风格", "Style selected")
            }, {
                uncertain = true; installedKnown = false; installationNotice = true
                status.text = t("未确认操作结果，正在核对安装状态。", "Operation not confirmed. Checking installation status.")
            })
            updateFooter()
            refreshInstalled()
        }
    }
    fun setBottomClearance(px: Int) { footer.setPadding(context.dp(16), context.dp(8), context.dp(16), px + context.dp(10)) }
    fun dispose() { closed = true; scope.close() }
}
