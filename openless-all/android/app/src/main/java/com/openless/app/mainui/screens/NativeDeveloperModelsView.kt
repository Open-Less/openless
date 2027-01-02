package com.openless.app.mainui.screens

import android.app.Activity
import android.content.DialogInterface
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

/** Developer configuration owns its loading, mutation and modal lifetimes independently of speech UI. */
internal class NativeDeveloperModelsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme,
    private val open: (Page, String?) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var closed = false
    var busy = false; private set
    private var snapshot: NativeSettingsSnapshot? = null
    private var dialog: NativeSheetDialog? = null
    private var editor: NativeChannelEditorView? = null
    private val providerMenu = NativeSettingsMenu(activity, theme)
    val hasModal get() = dialog?.isShowing == true || editor?.hasModal == true || providerMenu.isShowing || polish.hasModal
    private val pipeline = group(t("处理管线", "Processing pipeline"))
    private val speech = group(t("语音识别", "Speech recognition"))
    private val omni = group(t("多模态音频模型", "Multimodal audio models"))
    private val language = group(t("文字处理", "Text processing"))
    private val polish = NativePolishSettingsView(activity, gateway, caps, theme)
    private val status = MainUiViews.text(activity, "", 13f, theme.danger).apply { visibility = GONE }
    private val selector = NativeSegmentedControl(activity,
        listOf(t("传统模式", "Traditional"), t("多模态模型", "Multimodal model")), theme, ::selectPipeline)
    init {
        orientation = VERTICAL
        addView(polish, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
        omni.visibility = GONE
        val pipelineBody = MainUiViews.column(activity, 16)
        pipelineBody.addView(selector)
        pipelineBody.addView(MainUiViews.text(activity,
            t("传统模式：语音识别后交给文字模型处理。多模态模式：音频直接交给音频模型；翻译仍可使用文字模型。",
                "Traditional: transcribe speech, then process text. Multimodal: send audio directly to an audio model. Translation can still use the text model."), 13f, theme.secondaryText),
            LayoutParams(-1, -2).apply { topMargin = activity.dp(12) })
        pipeline.addControl(pipelineBody)
        addView(status, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
        language.footer(t("按顺序使用已启用渠道，勾选表示首选。LM Studio 连接电脑上的语言模型服务，不是手机离线语音模型。",
            "Enabled channels are used in order; the check marks the preferred channel. LM Studio connects to a language model server on a computer, not an offline speech model on this phone."))
        readPipeline()
        reloadChannels("asr")
        reloadChannels("llm")
        reloadOmni()
    }
    private fun group(title: String) = MainSettingsGroup(activity, title, theme, plain = true).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
    }
    private fun canAct() = !closed && !busy && !hasModal
    private fun message(text: String) { status.text = text; status.visibility = if (text.isEmpty()) GONE else VISIBLE }
    private fun action(group: MainSettingsGroup, title: String, detail: String = "", callback: () -> Unit) {
        group.addRow(MainSettingsRow(activity, title, subtitle = detail, theme = theme, plain = true,
            onClick = { if (canAct()) callback() }))
    }
    private fun <T> read(command: String, args: JSONObject, group: MainSettingsGroup, decode: (Any) -> T, done: (T) -> Unit) {
        if (command !in caps.commands) {
            group.addControl(MainUiViews.text(activity, t("当前版本暂不支持", "Not available in this version"), 14f, theme.secondaryText)); return
        }
        val loading = MainUiViews.text(activity, t("正在读取…", "Loading…"), 14f, theme.secondaryText).apply {
            setPadding(activity.dp(16), activity.dp(16), activity.dp(16), activity.dp(16))
        }
        group.addControl(loading)
        gateway.invoke(scope, command, args, decode) { result ->
            if (closed) return@invoke
            group.clearRows()
            result.fold(done) {
                action(group, t("无法读取，请重试", "Could not load; retry")) {
                    group.clearRows(); read(command, args, group, decode, done)
                }
            }
        }
    }
    private fun reloadChannels(kind: String) {
        val group = if (kind == "asr") speech else language
        group.clearRows()
        read("list_channels", JSONObject().put("kind", kind).put("configuredOnly", false), group, NativeScreenData::channels) { page ->
            if (kind == "llm" && page.items.isEmpty()) emptyModels(group)
            val preferred = page.activeChannelId
            if (!page.activeChannelReady) group.addControl(MainUiViews.text(activity,
                t("当前选中渠道尚未就绪，请检查配置或选择其他渠道", "The active channel is not ready. Check its configuration or select another channel."), 13f, theme.danger))
            page.items.forEach { channel ->
                val nativeSpeech = channel.provider in setOf("sherpa-onnx-local", "sherpa-onnx", "apple-speech")
                val loginBound = channel.provider in setOf("chatgpt_siwc", "codex_oauth")
                val detail = words.provider(channel.provider) + if (!channel.enabled) t(" · 已停用", " · Disabled") else ""
                providerRow(group, channel.name.ifBlank { words.provider(channel.provider) }, detail, channel.id == preferred,
                    choose = { if (nativeSpeech) open(Page.LOCAL_MODELS, null) else if (!loginBound) selectChannel(kind, channel) },
                    edit = if (nativeSpeech || loginBound) null else ({ editProvider(kind, channel.id) }),
                    delete = if (nativeSpeech || loginBound) null else ({ deleteChannel(kind, channel) }),
                    test = if (nativeSpeech || loginBound) null else testAction(kind, channel.id, channel.name.ifBlank { words.provider(channel.provider) }, channel.lastTestOk),
                    enabled = channel.enabled,
                    toggle = if (nativeSpeech || loginBound || "set_channel_enabled" !in caps.commands) null else ({
                        val command = NativeScreenData.channelCommand(kind, channel, NativeChannelAction.TOGGLE_ENABLED)
                        busy = true
                        gateway.invoke(scope, command.command, command.args, NativeScreenData::completedMutation) {
                            if (!closed) { busy = false; if (it.isFailure) message(t("保存未确认，请核对状态", "Save not confirmed; check status")); reloadChannels(kind) }
                        }
                    }))
            }
            action(group, t("+ 添加提供商", "+ Add provider")) { editProvider(kind, null) }
            if (kind == "asr") action(group, t("管理本地语音模型", "Manage Sherpa models"),
                t("下载与切换手机离线识别模型", "Download and select on-device speech recognition models")) { open(Page.LOCAL_MODELS, null) }
        }
    }
    /** One consistent content inset; fixed 44dp action slots never squeeze the text/check out of alignment. */
    private fun providerRow(group: MainSettingsGroup, title: String, detail: String, selected: Boolean,
        choose: () -> Unit, edit: (() -> Unit)?, delete: (() -> Unit)?,
        test: Pair<View, () -> Unit>? = null, enabled: Boolean = true, toggle: (() -> Unit)? = null) {
        val line = LinearLayout(activity).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(activity.dp(16), activity.dp(8), activity.dp(8), activity.dp(8))
        }
        val labels = MainUiViews.column(activity).apply {
            minimumHeight = activity.dp(48); gravity = Gravity.CENTER_VERTICAL
            background = ripple(theme.surface, activity.dp(12f), null, theme.accent)
            addView(MainUiViews.text(activity, title, 15.5f, theme.text, true))
            addView(MainUiViews.text(activity, detail, 12f, theme.secondaryText))
            contentDescription = "$title, $detail"
            isSelected = selected
            setOnClickListener { if (canAct()) choose() }
        }
        line.addView(labels, LayoutParams(0, -2, 1f))
        line.addView(MainUiViews.text(activity, if (selected) "✓" else "", 18f, theme.accent, true).apply {
            gravity = Gravity.CENTER; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LayoutParams(activity.dp(28), activity.dp(44)))
        fun button(glyph: SettingsGlyph, label: String, callback: (() -> Unit)?) {
            val button = NativeGlyphButton(activity, glyph, label, theme) { if (canAct()) callback?.invoke() }
            // Reserve the action slots on every row, including built-in/read-only providers.
            button.visibility = if (callback == null) INVISIBLE else VISIBLE
            line.addView(button, LayoutParams(activity.dp(44), activity.dp(44)))
        }
        button(SettingsGlyph.REFRESH, t("测试渠道", "Test channel") + ", $title", test?.second)
        button(if (enabled) SettingsGlyph.CLOSE else SettingsGlyph.CHECK,
            (if (enabled) t("停用渠道（保留配置）", "Disable channel (keep configuration)") else t("启用渠道", "Enable channel")) + ", $title", toggle)
        button(SettingsGlyph.PENCIL, t("配置$title", "Configure $title"), edit)
        button(SettingsGlyph.CLOSE, t("删除$title", "Delete $title"), delete)
        group.addControl(line)
        test?.let { group.addControl(it.first) }
    }
    private fun selectChannel(kind: String, channel: NativeChannel) {
        if (!canAct() || "reorder_channels" !in caps.commands || (!channel.enabled && "set_channel_enabled" !in caps.commands)) return
        busy = true
        fun done(success: Boolean) {
            busy = false
            if (!success) message(t("保存未确认，请核对状态", "Save not confirmed; check status"))
            reloadChannels(kind)
        }
        fun prefer() {
            val command = NativeScreenData.channelCommand(kind, channel.copy(enabled = true), NativeChannelAction.PREFER)
            gateway.invoke(scope, command.command, command.args, NativeScreenData::completedMutation) { if (!closed) done(it.isSuccess) }
        }
        if (channel.enabled) prefer() else gateway.invoke(scope, "set_channel_enabled",
            JSONObject().put("kind", kind).put("id", channel.id).put("enabled", true), NativeScreenData::completedMutation) {
            if (!closed) { if (it.isSuccess) prefer() else done(false) }
        }
    }
    private fun deleteChannel(kind: String, channel: NativeChannel) {
        if (!canAct() || "delete_channel" !in caps.commands) return
        val owner = NativeSheetDialog.Builder(activity, theme).asActionSheet()
            .setTitle(t("删除渠道？", "Delete channel?"))
            .setMessage(channel.name + "\n" + t("将删除配置与凭据，此操作不可撤销。", "Configuration and credentials will be removed. This cannot be undone."))
            .setNegativeButton(t("取消", "Cancel"), null)
            .setPositiveButton(t("删除", "Delete")) { _, _ -> performDelete(kind, channel) }.create()
        dialog = owner
        owner.setOnDismissListener { if(dialog === owner) dialog = null }
        owner.show()
    }
    private fun performDelete(kind: String, channel: NativeChannel) {
        if (closed || busy) return
        busy = true
        gateway.invoke(scope, "delete_channel", JSONObject().put("kind", kind).put("id", channel.id), NativeScreenData::completedMutation) {
            if (!closed) {
                busy = false
                if (it.isFailure) message(t("删除未确认，正在核对", "Deletion not confirmed; checking"))
                reloadChannels(kind)
            }
        }
    }
    private fun emptyModels(group: MainSettingsGroup) {
        group.addControl(MainUiViews.text(activity,
            t("尚未配置大模型渠道，点击下方添加提供商。", "No model channels configured. Tap Add provider below to get started."), 14f, theme.secondaryText))
    }
    private fun testAction(kind: String, id: String, name: String, lastTestOk: Boolean? = null): Pair<View, () -> Unit>? {
        if ("validate_native_channel" !in caps.commands) return null
        val resultLabel = MainUiViews.text(activity, if(lastTestOk == null) "" else name + " · " + if(lastTestOk) t("上次测试成功", "Last test succeeded") else t("上次测试失败，请重新测试", "Last test failed; test again"), 13f, if(lastTestOk == false) theme.danger else theme.secondaryText).apply {
            visibility = if(lastTestOk == null) GONE else VISIBLE
            setPadding(activity.dp(16), 0, activity.dp(16), activity.dp(12))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        return resultLabel to {
            busy = true
            resultLabel.visibility = VISIBLE
            resultLabel.setTextColor(theme.secondaryText)
            resultLabel.text = t("正在测试渠道…", "Testing channel…")
            gateway.invoke(scope, "validate_native_channel", JSONObject().put("kind", kind).put("id", id),
                { (it as JSONObject).getBoolean("ok") }) { result ->
                if (!closed) {
                    busy = false
                    val ok = result.getOrNull() == true
                    resultLabel.setTextColor(if (ok) theme.accent else theme.danger)
                    resultLabel.text = name + " · " + if (ok) t("测试成功：渠道连接正常", "Test succeeded: channel is reachable")
                        else t("测试失败：请检查凭据、模型、接口地址或网络后重试", "Test failed: check credentials, model, endpoint and network, then retry")
                }
            }
        }
    }
    private fun reloadOmni() {
        omni.clearRows()
        read("get_native_omni_status", JSONObject(), omni, { it as JSONObject }) { saved ->
            val active = saved.getString("activeOmniProvider")
            val configured = saved.optJSONArray("configuredProviders")
            val ids = (0 until (configured?.length() ?: 0)).map { configured!!.getString(it) }.toSet()
            read("list_provider_descriptors", JSONObject().put("kind", "omni"), omni, NativeScreenData::providerDescriptors) { providers ->
                if (ids.isEmpty()) emptyModels(omni)
                if (active !in ids) omni.addControl(MainUiViews.text(activity,
                    t("当前选中渠道尚未就绪，请检查配置或选择其他渠道", "The active channel is not ready. Check its configuration or select another channel."), 13f, theme.danger))
                providers.filter { it.providerType in ids || it.providerType == active }.forEach { provider ->
                    providerRow(omni, words.provider(provider.providerType), provider.defaultModel.orEmpty(), active == provider.providerType,
                        choose = {
                            if (active != provider.providerType && "set_native_omni_provider" in caps.commands) {
                                busy = true
                                gateway.invoke(scope, "set_native_omni_provider", JSONObject().put("id", provider.providerType),
                                    { (it as JSONObject).getString("activeOmniProvider") }) {
                                    if (!closed) { busy = false; if (it.getOrNull() != provider.providerType) message(t("选择未确认，请重新进入核对", "Selection not confirmed; reopen to check")); reloadOmni() }
                                }
                            }
                        }, edit = { editProvider("omni", provider.providerType) }, delete = null,
                        test = testAction("omni", provider.providerType, words.provider(provider.providerType)))
                }
                action(omni, t("+ 添加提供商", "+ Add provider")) {
                    val choices = providers.filter { it.providerType !in ids }
                    if (choices.isNotEmpty()) {
                        providerMenu.show(omni, choices.map { NativeSettingsMenu.Option(words.provider(it.providerType)) }, -1, true,
                            t("选择提供商", "Choose provider")) { index -> editProvider("omni", choices[index].providerType) }
                    }
                }
            }
        }
    }
    fun editProvider(kind: String, id: String?) {
        if (!canAct()) return
        lateinit var owner: NativeSheetDialog
        val next = NativeChannelEditorView(activity, gateway, caps, kind, id, theme) { if (!closed) owner.dismiss() }
        editor = next
        owner = NativeSheetDialog.Builder(activity, theme).asSettingsForm(tall = true)
            .setTitle(if (id != null) t("配置提供商", "Configure provider") else if (kind == "asr") t("添加语音识别提供商", "Add speech recognition provider") else t("添加文字处理提供商", "Add text processing provider"))
            .setView(next).setNegativeButton(t("关闭", "Close"), null).setPositiveButton(t("完成", "Done"), null).create()
        dialog = owner
        owner.setOnDismissListener {
            next.close(); if (editor === next) editor = null; if (dialog === owner) dialog = null
            if (!closed) { if (kind == "omni") reloadOmni() else reloadChannels(kind) }
        }
        owner.show()
        owner.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener { next.save() }
        next.onValidityChanged = { valid ->
            owner.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled = valid
            owner.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled = !next.busy
            owner.setCancelable(!next.busy); owner.setCanceledOnTouchOutside(!next.busy)
        }
    }
    private fun bindPipeline(saved: NativeSettingsSnapshot, animate: Boolean) {
        snapshot = saved
        if (saved.preferences.pipelineMode !in setOf("traditional", "multimodal")) {
            selector.setControlsEnabled(false)
            message(t("当前处理方式暂不支持在此修改", "The current processing mode cannot be changed here"))
            speech.visibility = VISIBLE; omni.visibility = VISIBLE; language.visibility = VISIBLE
            return
        }
        val multimodal = saved.preferences.pipelineMode == "multimodal" && saved.preferences.multimodalEnabled
        if (animate && isLaidOut && nativeMotionEnabled()) {
            android.transition.TransitionManager.beginDelayedTransition(this, android.transition.TransitionSet().apply {
                ordering = android.transition.TransitionSet.ORDERING_TOGETHER
                addTransition(android.transition.ChangeBounds())
                addTransition(android.transition.Fade())
                duration = 300L
                interpolator = android.view.animation.PathInterpolator(0f, 0f, .58f, 1f)
            })
        }
        selector.select(if (multimodal) 1 else 0, false)
        speech.visibility = if (multimodal) GONE else VISIBLE
        omni.visibility = if (multimodal) VISIBLE else GONE
        language.visibility = if (multimodal) GONE else VISIBLE
        selector.setControlsEnabled(saved.preferences.pipelineMode in setOf("traditional", "multimodal") && "update_setting_fields" in caps.commands)
    }
    private fun readPipeline() {
        selector.setControlsEnabled(false)
        if ("get_settings_snapshot" !in caps.commands) { message(t("无法读取处理方式", "Processing mode unavailable")); return }
        busy = true
        gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { reply ->
            if (!closed) { busy = false; reply.fold({ bindPipeline(it, false) }, { message(t("无法读取处理方式，请重新进入此页", "Could not read processing mode. Reopen this page.")) }) }
        }
    }
    private fun selectPipeline(index: Int) {
        val before = snapshot ?: return
        if (!canAct() || "update_setting_fields" !in caps.commands) return
        val next = index == 1
        if (next == (before.preferences.pipelineMode == "multimodal" && before.preferences.multimodalEnabled)) return
        busy = true; selector.setControlsEnabled(false)
        gateway.invoke(scope, "update_setting_fields", NativeScreenData.pipelinePatch(before, next), NativeScreenData::settingsSnapshot) { reply ->
            if (closed) return@invoke
            busy = false
            val saved = reply.getOrNull()?.takeIf { it.revision > before.revision && it.preferences.multimodalEnabled == next && it.preferences.pipelineMode == if (next) "multimodal" else "traditional" }
            if (saved != null) { message(""); bindPipeline(saved, true) }
            else { message(t("保存未确认，请核对状态", "Save not confirmed; check status")); readPipeline() }
        }
    }
    fun close() {
        providerMenu.dismiss()
        closed = true; polish.close(); editor?.close(); editor = null; dialog?.dismiss(); dialog = null
        scope.close(); android.transition.TransitionManager.endTransitions(this)
    }
}
