package com.openless.app.mainui.screens

import android.content.Context
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import com.openless.app.mainui.components.*
import org.json.JSONObject

/** P12 market detail and its content page. Verified local identity can activate without remote preview. */
internal class NativeStyleDetailView(context: Context, private val gateway: com.openless.app.mainui.core.NativeUiGateway,
    private val state: NativeMarketState, private val id: String, summary: NativeMarketPack?,
    private val commands: Set<String>, private val theme: MainUiTheme, private val close: () -> Unit
) : LinearLayout(context) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var full: NativeMarketDetail? = null
    private var local: NativeInstalledStyleDetail? = null
    private var summary = summary
    private var closed = false
    private var readEpoch = 0L
    private var localEpoch = 0L
    private var loading = true
    private var detailFailed = false
    private var installedKnown = false
    private var uncertain = false
    private var installationNotice = false
    private val headerTitle = MainUiViews.text(context, "", 17f, theme.text, true).apply { gravity = Gravity.CENTER; setSingleLine(true); ellipsize = android.text.TextUtils.TruncateAt.END }
    private val headerCopy = NativeGlyphButton(context, SettingsGlyph.COPY, t("复制内容", "Copy content"), theme) { copyContent() }
    private val content = MainUiViews.column(context, MainUiSpace.PAGE)
    internal val scroll = ScrollView(context).apply { clipToPadding = false; addView(content) }
    private val root = MainUiViews.column(context)
    private val preview = MainUiViews.column(context)
    private val summaryCard = MainUiViews.card(context, theme)
    private val name = MainUiViews.text(context, "", 18f, theme.text, true)
    private val description = MainUiViews.text(context, "", 15f, theme.secondaryText)
    private val metadata = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val version = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val detailStatus = MainUiViews.text(context, "", 14f, theme.secondaryText)
    private val retry = MainUiViews.action(context, t("重试详情", "Retry details"), theme, false) { if (!busy) reload() }
    private val body = MainUiViews.text(context, "", 16f, theme.text).apply { setTextIsSelectable(true) }
    private val bodyMotion = NativeTextTransition(body)
    private val contentRetry = MainUiViews.action(context, t("重新读取内容", "Reload content"), theme, false) { if (!busy) refreshInstalled() }
    private val footer = MainUiViews.column(context)
    private val status = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val install = MainUiViews.action(context, "", theme) {
        val installed = NativeScreenData.installedMatch(state.installed, id)
        val command = if (installed == null) "install_native_marketplace_pack" else "activate_native_style"
        val target = installed?.id ?: id
        if (canOperate(command, target)) operate(command, target)
    }.apply { background = rounded(theme.accent, context.dp(24f)); minimumHeight = context.dp(48); stateListAnimator = null; elevation = 0f }
    private val installationRetry = MainUiViews.action(context, t("重新读取安装状态", "Reload installation status"), theme, false) { refreshInstalled() }
    private val segments = NativeSegmentedControl(context, listOf(t("语音提示词", "Prompt"), t("使用示例", "Examples")), theme) {
        state.contentSegment = it; bindContent()
    }
    var busy = false
        private set
    init {
        orientation = VERTICAL; setBackgroundColor(theme.canvas)
        if (state.detailId != id) { state.detailId = id; state.contentOpen = false; state.contentSegment = 0; state.detailScroll = 0 }
        addView(FrameLayout(context).apply {
            minimumHeight = context.dp(56)
            addView(headerTitle, FrameLayout.LayoutParams(-1, -1).apply { marginStart = context.dp(72); marginEnd = context.dp(72) })
            addView(MainUiViews.action(context, "‹", theme, false) { if (!busy) { if (!closeContent()) close() } }.apply {
                contentDescription = t("返回", "Back"); textSize = 28f; setPadding(0, 0, 0, 0); background = dockGlass(context, theme)
            }, FrameLayout.LayoutParams(context.dp(48), context.dp(48), Gravity.START or Gravity.CENTER_VERTICAL).apply { marginStart = context.dp(16) })
            addView(headerCopy, FrameLayout.LayoutParams(context.dp(48), context.dp(48), Gravity.END or Gravity.CENTER_VERTICAL).apply { marginEnd = context.dp(16) })
        }, LayoutParams(-1, context.dp(56)))
        addView(scroll, LayoutParams(-1, 0, 1f))
        summaryCard.addView(LinearLayout(context).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; isBaselineAligned = false
            addView(ImageView(context).apply {
                setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.SPARKLE, theme.accent))
                setPadding(context.dp(8), context.dp(8), context.dp(8), context.dp(8)); background = rounded(theme.accentSoft, context.dp(12f))
                importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LayoutParams(context.dp(36), context.dp(36)).apply { marginEnd = context.dp(12) })
            addView(MainUiViews.column(context).apply { addView(name); addView(description, LayoutParams(-1, -2).apply { topMargin = context.dp(2) }) }, LayoutParams(0, -2, 1f))
        })
        summaryCard.addView(metadata, LayoutParams(-1, -2).apply { topMargin = context.dp(10) })
        summaryCard.addView(version, LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
        root.addView(summaryCard, LayoutParams(-1, -2).apply { bottomMargin = context.dp(16) })
        val rows = MainUiViews.card(context, theme, 0)
        listOf(t("语音提示词", "Prompt"), t("使用示例", "Examples")).forEachIndexed { index, label ->
            if (index > 0) rows.addView(View(context).apply { setBackgroundColor(theme.outline) }, LayoutParams(-1, context.dp(1)).apply { marginStart = context.dp(16); marginEnd = context.dp(16) })
            rows.addView(MainUiViews.action(context, label, theme, false) { showContent(index) }.apply {
                gravity = Gravity.START or Gravity.CENTER_VERTICAL; textSize = 17f; setTextColor(theme.text)
                background = rounded(android.graphics.Color.TRANSPARENT, context.dp(24f)); minimumHeight = context.dp(52)
                stateListAnimator = null; elevation = 0f
                val chevron = SettingsGlyphDrawable(SettingsGlyph.CHEVRON, theme.secondaryText).apply { setBounds(0, 0, context.dp(15), context.dp(15)) }
                setCompoundDrawablesRelative(null, null, chevron, null)
            }, LayoutParams(-1, -2))
        }
        root.addView(rows, LayoutParams(-1, -2).apply { bottomMargin = context.dp(16) })
        root.addView(detailStatus); root.addView(retry)
        preview.addView(segments, LayoutParams(-1, -2).apply { bottomMargin = context.dp(16) })
        preview.addView(body, LayoutParams(-1, -2))
        preview.addView(contentRetry, LayoutParams(-1, -2).apply { topMargin = context.dp(12) })
        content.addView(root); content.addView(preview)
        footer.addView(install, LayoutParams(-1, -2)); footer.addView(status, LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        footer.addView(installationRetry)
        content.addView(footer, LayoutParams(-1, -2).apply { topMargin = context.dp(16) })
        segments.select(state.contentSegment, animate = false)
        reload()
    }
    private fun reload() {
        val epoch = ++readEpoch
        detailFailed = false; loading = true; installedKnown = false
        bindSummary(); updateFooter()
        gateway.invoke(scope, "get_native_marketplace_detail", JSONObject().put("id", id), NativeScreenData::marketplaceDetail) { reply ->
            if (closed || epoch != readEpoch) return@invoke
            loading = false
            val detail = reply.getOrNull()?.takeIf { it.pack.id == id }
            if (detail == null) detailFailed = true else { full = detail; summary = detail.pack }
            bindSummary(); updateFooter()
        }
        refreshInstalled(epoch)
    }
    private fun refreshInstalled(epoch: Long = readEpoch) {
        val ticket = ++state.installationEpoch
        gateway.invoke(scope, "list_style_packs", decode = NativeScreenData::installedStyles) { reply ->
            if (closed || readEpoch != epoch || ticket != state.installationEpoch) return@invoke
            reply.fold({ installed ->
                state.installed = installed; installedKnown = true; state.installedKnown = true; uncertain = false
                if (installationNotice) { status.text = ""; installationNotice = false }
                val match = NativeScreenData.installedMatch(installed, id)
                if (match != null && "get_native_style_detail" in commands) readLocal(match.id)
            }, {
                installedKnown = false; state.installedKnown = false; installationNotice = true
                status.text = t("无法确认安装状态，请重新读取。", "Could not confirm installation status. Reload to check.")
            })
            bindSummary(); updateFooter()
        }
    }
    private fun readLocal(localId: String) {
        val epoch = ++localEpoch
        gateway.invoke(scope, "get_native_style_detail", JSONObject().put("id", localId), NativeScreenData::installedStyleDetail) { reply ->
            if (closed || epoch != localEpoch || NativeScreenData.installedMatch(state.installed, id)?.id != localId) return@invoke
            local = reply.getOrNull()?.takeIf { it.style.id == localId }; bindContent()
        }
    }
    private fun bindSummary() {
        val pack = summary
        name.text = pack?.name ?: NativeScreenData.installedMatch(state.installed, id)?.name ?: t("市场详情", "Market details")
        description.text = pack?.description.orEmpty()
        metadata.text = pack?.let { marketMeta(it, copy) }.orEmpty()
        metadata.visibility = if (metadata.text.isEmpty()) GONE else VISIBLE
        version.text = listOfNotNull(pack?.version?.takeIf(String::isNotBlank)?.let { t("版本：$it", "Version: $it") },
            pack?.baseMode?.takeIf(String::isNotBlank)?.let { t("基础模式：$it", "Base mode: $it") }).joinToString(" · ")
        version.visibility = if (version.text.isEmpty()) GONE else VISIBLE
        detailStatus.text = when { loading -> t("正在读取详情…", "Loading details…"); detailFailed -> t("无法读取市场详情", "Could not load market details"); else -> "" }
        detailStatus.visibility = if (detailStatus.text.isEmpty()) GONE else VISIBLE
        retry.visibility = if (detailFailed) VISIBLE else GONE
        bindContent()
    }
    internal fun showContent(segment: Int) {
        if (closed || busy) return
        state.detailScroll = scroll.scrollY; state.contentOpen = true; state.contentSegment = segment
        segments.select(segment, animate = false); bindContent(); scroll.scrollTo(0, 0)
    }
    fun closeContent(): Boolean {
        if (!state.contentOpen || busy) return false
        state.contentOpen = false; bindContent(); scroll.post { if (!closed) scroll.scrollTo(0, state.detailScroll) }; return true
    }
    private fun actualContent(): String = if (state.contentSegment == 0) full?.prompt?.takeIf(String::isNotBlank) ?: local?.prompt.orEmpty()
        else local?.examples?.joinToString("\n\n") { listOf(it.title, t("原文", "Input") + ":\n" + it.input, t("结果", "Output") + ":\n" + it.output).filter(String::isNotBlank).joinToString("\n") }.orEmpty()
    private fun bindContent() {
        beginContentTransition(content)
        root.visibility = if (state.contentOpen) GONE else VISIBLE
        preview.visibility = if (state.contentOpen) VISIBLE else GONE
        headerTitle.text = if (!state.contentOpen) name.text else if (state.contentSegment == 0) t("语音提示词", "Prompt") else t("使用示例", "Examples")
        val text = actualContent()
        val installed = NativeScreenData.installedMatch(state.installed, id)
        bodyMotion.bind(text.ifBlank {
            if (state.contentSegment != 1) t("暂无可预览内容", "No preview content available")
            else if (local != null) t("此风格未提供使用示例", "This style provides no examples")
            else if (installed != null) t("本地示例暂不可用，请重新读取内容", "Local examples unavailable; reload content")
            else t("市场预览未提供示例，安装后可查看风格包中的真实示例", "The market preview provides no examples. Install to inspect actual examples in the style pack")
        })
        contentRetry.visibility = if (state.contentOpen && text.isBlank() && installed != null && local == null && "get_native_style_detail" in commands) VISIBLE else GONE
        headerCopy.visibility = if (state.contentOpen) VISIBLE else GONE
        headerCopy.isEnabled = text.isNotBlank()
    }
    private fun copyContent() {
        val text = actualContent()
        if (text.isBlank() || text.toByteArray(Charsets.UTF_8).size > 512000) { NativeToast.show(context, t("内容为空或过长，未复制", "Content empty or too large; not copied"), theme); return }
        val copied = runCatching { (context.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager)
            .setPrimaryClip(android.content.ClipData.newPlainText("OpenLess", text)) }.isSuccess
        NativeToast.show(context, if (copied) t("已复制内容", "Content copied") else t("复制失败", "Copy failed"), theme)
    }
    private fun updateFooter() {
        val installed = NativeScreenData.installedMatch(state.installed, id)
        install.text = when { busy -> t("正在处理…", "Working…"); installed?.active == true -> t("当前使用", "Current style"); installed != null -> t("使用此风格", "Use this style"); else -> t("下载并安装", "Download and install") }
        val command = if (installed == null) "install_native_marketplace_pack" else "activate_native_style"
        install.visibility = if (command in commands || installed?.active == true) VISIBLE else GONE
        install.isEnabled = canOperate(command, installed?.id ?: id)
        segments.setControlsEnabled(!busy)
        status.visibility = if (status.text.isEmpty()) GONE else VISIBLE
        installationRetry.visibility = if (!installedKnown && !loading && !busy) VISIBLE else GONE
    }
    private fun canOperate(command: String, target: String): Boolean {
        val installed = NativeScreenData.installedMatch(state.installed, id)
        return !closed && !busy && installedKnown && !uncertain && (installed != null || full != null) && installed?.active != true &&
            command in commands && command == (if (installed == null) "install_native_marketplace_pack" else "activate_native_style") && target == (installed?.id ?: id)
    }
    private fun operate(command: String, target: String) {
        busy = true; state.installationEpoch++; status.text = ""; installationNotice = false; updateFooter()
        gateway.invoke(scope, command, JSONObject().put("id", target), decode = { value ->
            val pack = NativeScreenData.installedStyles(org.json.JSONArray().put(value)).single()
            check(if (command == "activate_native_style") pack.id == target && pack.active else pack.id == id || pack.originPackId == id)
            pack
        }) { result ->
            if (closed) return@invoke
            busy = false
            result.fold({ pack ->
                if (pack.active) state.installed = state.installed.map { it.copy(active = false) }
                state.installed = state.installed.filterNot { it.id == pack.id } + pack
                status.text = if (command == "install_native_marketplace_pack") t("已安装", "Installed") else t("已切换风格", "Style selected")
                NativeToast.show(context, status.text, theme)
            }, {
                uncertain = true; installedKnown = false; installationNotice = true
                status.text = t("未确认操作结果，正在核对安装状态。", "Operation not confirmed. Checking installation status.")
            })
            updateFooter(); refreshInstalled()
        }
    }
    fun setBottomClearance(px: Int) { content.setPadding(context.dp(16), context.dp(16), context.dp(16), px + context.dp(16)) }
    fun dispose() { bodyMotion.cancel(); android.transition.TransitionManager.endTransitions(content); closed = true; readEpoch++; localEpoch++; scope.close() }
}
