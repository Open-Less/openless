package com.openless.app.mainui.screens

import android.app.Activity
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

/** Channel lists stay mounted while a CAS-confirmed pipeline change updates only relevant groups. */
internal class NativeSpeechSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme,
    private val open: (Page, String?) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private var closed = false
    var busy = false
        private set
    private var snapshot: NativeSettingsSnapshot? = null
    private val pipeline = MainSettingsGroup(activity, t("处理方式", "Pipeline mode"), theme)
    private val speech = MainSettingsGroup(activity, t("语音识别", "Speech recognition"), theme)
    private val language = MainSettingsGroup(activity, t("文字处理", "Text processing"), theme)
    private val omni = MainSettingsGroup(activity, t("多模态音频模型", "Multimodal audio models"), theme)
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText).apply {
        visibility = View.GONE
        setPadding(activity.dp(16), activity.dp(8), activity.dp(16), activity.dp(8))
    }
    private fun updateStatus(message: String) {
        status.text = message
        status.visibility = if (message.isEmpty()) View.GONE else View.VISIBLE
    }
    private val selector = NativeSegmentedControl(activity,
        listOf(t("转写＋润色", "Transcribe + polish"), t("多模态音频", "Multimodal audio")), theme, ::selectPipeline)
    private val canChoosePipeline = "get_native_omni_status" in caps.commands
    private fun t(zh: String, en: String) = copy.text(zh, en)
    init {
        orientation = VERTICAL
        if (canChoosePipeline) {
            addGroup(pipeline)
            pipeline.addControl(selector)
            pipeline.rows.addView(status)
            pipeline.footer(t("切换处理方式不会删除其他模式的渠道或密钥。", "Switching pipelines does not delete the other mode's providers or keys."))
            readPipeline()
        }
        addGroup(speech); addGroup(language)
        if (canChoosePipeline) addGroup(omni)
        channels("asr", Page.ASR_EDITOR, speech)
        channels("llm", Page.LLM_EDITOR, language)
        speech.footer(t("已启用的首选渠道优先用于识别；本地 Sherpa 模型在模型管理页配置。", "The preferred enabled channel is used first. Manage local Sherpa recognition on the models page."))
        language.footer(t("用于润色与翻译。未配置时，可继续使用不依赖文字模型的识别方式。", "Used for polishing and translation. Recognition without a text model remains available."))
        if (canChoosePipeline) read("get_native_omni_status", target = omni, decode = { (it as JSONObject).getString("activeOmniProvider") }) { active ->
            read("list_provider_descriptors", JSONObject().put("kind", "omni"), omni, NativeScreenData::providerDescriptors) { providers ->
                providers.forEach { provider -> row(omni, words.provider(provider.providerType), if (active == provider.providerType) t("当前使用", "Current") else "") {
                    open(Page.OMNI_EDITOR, provider.providerType)
                } }
            }
        }
        val models = MainSettingsGroup(activity, t("本地模型", "Local models"), theme)
        addGroup(models)
        row(models, t("管理本地语音模型", "Manage Sherpa models"), detail = t("下载、检查、切换与清理", "Downloads, checks, selection and cleanup")) { open(Page.LOCAL_MODELS, null) }
        models.footer(t("本地模型能力由当前设备与宿主提供；未支持管理时只显示只读目录。", "Availability depends on the device and host. Older hosts provide a read-only catalog."))
    }
    private fun addGroup(group: MainSettingsGroup) {
        addView(group, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
    }
    private fun row(group: MainSettingsGroup, title: String, value: String = "", detail: String = "", tap: () -> Unit) {
        group.addRow(MainSettingsRow(activity, title, value, detail, theme = theme, glyph = SettingsGlyph.WAVE,
            onClick = { if (!closed && !busy) tap() }))
    }
    private fun <T> read(command: String, args: JSONObject = JSONObject(), target: MainSettingsGroup,
                         decode: (Any) -> T, done: (T) -> Unit) {
        if (command !in caps.commands) {
            target.rows.addView(MainUiViews.text(activity, t("当前版本暂不支持", "Not available in this version"), 14f, theme.secondaryText))
            return
        }
        val loading = MainUiViews.text(activity, t("正在读取…", "Loading…"), 14f, theme.secondaryText)
        target.rows.addView(loading)
        gateway.invoke(scope, command, args, decode) { reply ->
            if (closed) return@invoke
            target.rows.removeView(loading)
            reply.fold(done) {
                val error = MainUiViews.text(activity, t("无法读取，请重试", "Could not load; retry"), 14f, theme.danger)
                val retry = MainUiViews.action(activity, t("重新读取", "Retry"), theme, false) {}
                target.rows.addView(error); target.rows.addView(retry)
                retry.setOnClickListener { if (!closed && !busy) {
                    target.rows.removeView(error); target.rows.removeView(retry)
                    read(command, args, target, decode, done)
                } }
            }
        }
    }
    private fun channels(kind: String, editor: Page, group: MainSettingsGroup) {
        read("list_channels", JSONObject().put("kind", kind), group, NativeScreenData::channels) { page ->
            if (page.items.size < page.total) group.footer(t("仅显示前 100 个渠道。", "Showing the first 100 channels."))
            val preferred = page.items.firstOrNull { it.enabled }?.id
            page.items.forEach { channel -> row(group, channel.name, when {
                !channel.enabled -> t("已停用", "Disabled")
                channel.id == preferred -> t("首选", "Preferred")
                else -> t("已启用", "Enabled")
            }, words.provider(channel.provider)) { open(editor, channel.id) } }
            row(group, t("添加提供商", "Add provider")) { open(editor, null) }
        }
    }
    private fun showPipeline(saved: NativeSettingsSnapshot): Boolean {
        snapshot = saved
        if (saved.preferences.pipelineMode !in setOf("traditional", "multimodal")) {
            updateStatus(t("当前处理方式暂不支持在此修改", "The current processing mode cannot be changed here"))
            speech.visibility = View.VISIBLE; omni.visibility = View.VISIBLE
            return false
        }
        val multimodal = saved.preferences.pipelineMode == "multimodal" && saved.preferences.multimodalEnabled
        selector.select(if (multimodal) 1 else 0, animate = false)
        if (isLaidOut && isShown && android.animation.ValueAnimator.areAnimatorsEnabled()) {
            android.transition.TransitionManager.beginDelayedTransition(this,
                android.transition.AutoTransition().setDuration(220L))
        }
        speech.visibility = if (multimodal) View.GONE else View.VISIBLE
        language.visibility = View.VISIBLE // Translation can still use the configured text channel.
        omni.visibility = if (multimodal) View.VISIBLE else View.GONE
        return true
    }
    private fun readPipeline() {
        selector.setControlsEnabled(false)
        if ("get_settings_snapshot" !in caps.commands) {
            updateStatus(t("无法读取处理方式", "Processing mode unavailable"))
            return
        }
        busy = true
        gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { reply ->
            if (closed) return@invoke
            busy = false
            reply.fold({ selector.setControlsEnabled(showPipeline(it) && "update_setting_fields" in caps.commands) }, {
                updateStatus(t("无法读取处理方式，请重新进入此页", "Could not read processing mode. Reopen this page."))
            })
        }
    }
    private fun selectPipeline(index: Int) {
        val before = snapshot ?: return
        if (closed || busy || "update_setting_fields" !in caps.commands) return
        val next = index == 1
        val current = before.preferences.pipelineMode == "multimodal" && before.preferences.multimodalEnabled
        if (next == current) return
        busy = true; selector.setControlsEnabled(false)
        updateStatus(t("正在保存…", "Saving…"))
        gateway.invoke(scope, "update_setting_fields", NativeScreenData.pipelinePatch(before, next), NativeScreenData::settingsSnapshot) { reply ->
            if (closed) return@invoke
            busy = false
            val saved = reply.getOrNull()?.takeIf { it.revision > before.revision && it.preferences.multimodalEnabled == next &&
                it.preferences.pipelineMode == if (next) "multimodal" else "traditional" }
            if (saved != null) {
                showPipeline(saved)
                updateStatus("")
                selector.setControlsEnabled(true)
                NativeToast.show(activity, t("已自动保存", "Saved automatically"), theme)
            } else {
                updateStatus(t("保存结果未确认，正在核对状态", "Save not confirmed. Checking status."))
                readPipeline() // A read reconciles uncertainty; never replay the dispatched mutation.
            }
        }
    }
    fun close() { closed = true; scope.close(); android.transition.TransitionManager.endTransitions(this) }
}
