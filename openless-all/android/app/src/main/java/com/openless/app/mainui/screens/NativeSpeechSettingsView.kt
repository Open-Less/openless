package com.openless.app.mainui.screens

import android.app.Activity
import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.view.View
import androidx.core.content.ContextCompat
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

/** Channel lists stay mounted while a CAS-confirmed pipeline change updates only relevant groups. */
internal class NativeSpeechSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme,
    private val developer: Boolean = false,
    private val open: (Page, String?) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private var closed = false
    var busy = false
        private set
    private var snapshot: NativeSettingsSnapshot? = null
    private var dialog: NativeSheetDialog? = null
    private val captureMenu = NativeSettingsMenu(activity, theme)
    private var editor: NativeChannelEditorView? = null
    val hasModal get() = dialog?.isShowing == true || captureMenu.isShowing
    private var localModels = emptyList<NativeLocalModel>()
    private var activeModel: String? = null
    private var localRead = false
    private var modelReading = false
    private var channelsLoaded = false
    private var asrChannels = emptyList<NativeChannel>()
    private var downloadPhase: String? = null
    private var modelFailure = false
    private var localChoice: MainSettingsRow? = null
    private var apiChoice: MainSettingsRow? = null
    private var resources: MainSettingsGroup? = null
    private var permissionRow: MainSettingsRow? = null
    private var micGate: LinearLayout? = null
    private val pipeline = MainSettingsGroup(activity, t("处理管线", "Processing pipeline"), theme, plain = true)
    private val speech = MainSettingsGroup(activity, t("语音识别提供商", "Speech recognition providers"), theme, plain = true)
    private val language = MainSettingsGroup(activity, t("文字处理", "Text processing"), theme, plain = true)
    private val omni = MainSettingsGroup(activity, t("多模态音频模型", "Multimodal audio models"), theme, plain = true)
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText).apply {
        visibility = View.GONE
        setPadding(activity.dp(16), activity.dp(8), activity.dp(16), activity.dp(8))
    }
    private fun updateStatus(message: String) {
        status.text = message
        status.visibility = if (message.isEmpty()) View.GONE else View.VISIBLE
    }
    private val selector = NativeSegmentedControl(activity,
        listOf(t("传统模式", "Traditional"), t("多模态模型", "Multimodal model")), theme, ::selectPipeline)
    private val canChoosePipeline = "get_native_omni_status" in caps.commands
    private fun t(zh: String, en: String) = copy.text(zh, en)
    init {
        orientation = VERTICAL
        if (!developer) buildVoicePage()
        if (developer && canChoosePipeline) {
            addGroup(pipeline)
            pipeline.addControl(selector)
            pipeline.addControl(NativeSwitch(activity, theme).apply { text = t("自动润色", "Automatic polishing"); isEnabled = false; contentDescription = t("自动润色：当前宿主未开放此配置", "Automatic polishing: configuration unavailable") })
            pipeline.rows.addView(status)
            pipeline.footer(t("切换处理方式不会删除其他模式的渠道或密钥。", "Switching pipelines does not delete the other mode's providers or keys."))
            readPipeline()
        }
        if (developer) { addGroup(speech); addGroup(language) }
        if (developer && canChoosePipeline) addGroup(omni)
        if (developer) channels("asr", Page.ASR_EDITOR, speech)
        if (developer) channels("llm", Page.LLM_EDITOR, language)
        speech.footer(t("已启用的首选渠道优先用于识别；本地 Sherpa 模型在模型管理页配置。", "The preferred enabled channel is used first. Manage local Sherpa recognition on the models page."))
        language.footer(t("用于润色与翻译。未配置时，可继续使用不依赖文字模型的识别方式。", "Used for polishing and translation. Recognition without a text model remains available."))
        if (developer && canChoosePipeline) read("get_native_omni_status", target = omni, decode = { (it as JSONObject).getString("activeOmniProvider") }) { active ->
            read("list_provider_descriptors", JSONObject().put("kind", "omni"), omni, NativeScreenData::providerDescriptors) { providers ->
                var current = active
                val choices = mutableListOf<Pair<String, MainSettingsRow>>()
                providers.forEach { provider ->
                    val name = words.provider(provider.providerType)
                    val line = LinearLayout(activity).apply { orientation = HORIZONTAL; gravity = android.view.Gravity.CENTER_VERTICAL }
                    val choice = MainSettingsRow(activity, name, if (current == provider.providerType) "✓" else "", theme = theme, plain = true, disclosure = false, onClick = {
                        if (canAct() && "set_native_omni_provider" in caps.commands && current != provider.providerType) {
                            busy = true
                            gateway.invoke(scope, "set_native_omni_provider", JSONObject().put("kind", "omni").put("id", provider.providerType), { (it as JSONObject).getString("activeOmniProvider") }) { result ->
                                if (!closed) {
                                    busy = false
                                    if (result.getOrNull() == provider.providerType) {
                                        current = provider.providerType
                                        choices.forEach { (id, row) -> row.bindValue(if (id == current) "✓" else "") }
                                    } else choices.forEach { it.second.isEnabled = false }
                                    NativeToast.show(activity, if (result.getOrNull() == provider.providerType) t("已设为当前使用", "Provider selected") else t("选择未确认，请重新进入核对", "Selection not confirmed; reopen to check"), theme)
                                }
                            }
                        }
                    })
                    choices += provider.providerType to choice
                    line.addView(choice, LayoutParams(0, -2, 1f))
                    line.addView(NativeGlyphButton(activity, SettingsGlyph.PENCIL, t("配置$name", "Configure $name"), theme) { editProvider("omni", provider.providerType) }, LayoutParams(activity.dp(44), activity.dp(44)))
                    omni.addControl(line)
                }
            }
        }
        if (!developer && canChoosePipeline) readPipeline()
        if (!developer && "list_channels" in caps.commands) gateway.invoke(scope, "list_channels", JSONObject().put("kind", "asr"), NativeScreenData::channels) { reply ->
            if (!closed) { asrChannels = reply.getOrNull()?.items.orEmpty(); channelsLoaded = reply.isSuccess; bindEngines() }
        }
        refreshModels()
        refreshPlatformStatus()
    }
    /** P13 order is deliberate. Android-only service configuration follows these four groups. */
    private fun buildVoicePage() {
        micGate = MainUiViews.card(activity, theme).apply {
            addView(MainUiViews.text(activity, t("未开启麦克风权限，无法进行语音转写", "Microphone access is required for transcription"), 16f, theme.text, true))
            addView(MainUiViews.action(activity, t("前往授权", "Grant access"), theme, false) { openMicrophoneSettings() })
        }.also { addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) }) }
        val engines = MainSettingsGroup(activity, t("语音识别引擎", "Speech recognition engine"), theme, plain = true)
        addGroup(engines)
        localChoice = MainSettingsRow(activity, t("本地语音模型", "On-device speech"),
            subtitle = t("本机识别 · 离线可用", "On-device recognition · Available offline"), theme = theme,
            plain = true, disclosure = false, onClick = { if (canAct()) chooseModel() }).also(engines::addRow)
        apiChoice = MainSettingsRow(activity, t("自定义语音 API", "Custom speech API"),
            subtitle = t("使用已配置的语音识别提供商", "Use a configured speech recognition provider"), theme = theme,
            plain = true, disclosure = false, onClick = { if (canAct()) open(Page.DEVELOPER, null) }).also(engines::addRow)
        resources = MainSettingsGroup(activity, t("模型与资源", "Models and resources"), theme, plain = true).also(::addGroup)
        renderResources()
        val capture = MainSettingsGroup(activity, t("采集与权限", "Capture and permissions"), theme, plain = true)
        addGroup(capture)
        lateinit var captureRow: MainSettingsRow
        captureRow = MainSettingsRow(activity, t("语音采集方式", "Voice capture mode"), t("按需开启 ⌄", "On demand ⌄"),
            theme = theme, plain = true, disclosure = false, valueColor = theme.accent, onClick = {
                if (canAct()) captureMenu.show(captureRow, listOf(
                    NativeSettingsMenu.Option(t("按需开启", "On demand"), t("说话时启动采集", "Start capture when speaking")),
                    NativeSettingsMenu.Option(t("键盘保活", "Keyboard keepalive"), t("键盘展开时待命 · Android 暂不支持", "Stand by with keyboard · Unsupported on Android"), false),
                    NativeSettingsMenu.Option(t("常驻监听", "Always listening"), t("持续就绪零延迟 · Android 暂不支持", "Always ready · Unsupported on Android"), false)
                ), 0) { }
            })
        capture.addRow(captureRow)
        permissionRow = MainSettingsRow(activity, t("麦克风权限", "Microphone permission"), theme = theme,
            plain = true, valueColor = theme.accent, onClick = { if (canAct()) openMicrophoneSettings() }).also(capture::addRow)
        val audio = MainSettingsGroup(activity, t("音频处理", "Audio processing"), theme, plain = true)
        addGroup(audio)
        row(audio, t("语音增强", "Voice enhancement"), detail = t("降噪 · AGC · 去混响 · 均衡器", "Noise reduction · AGC · Dereverb · Equalizer")) {
            open(Page.AUDIO_ENHANCEMENT, null)
        }
        audio.footer(t("音频处理配置暂不支持在此修改。", "Audio processing settings are not editable on this host."))
    }
    private fun canAct() = !closed && !busy && !hasModal
    private fun show(next: NativeSheetDialog) {
        dialog?.dismiss(); dialog = next
        next.setOnDismissListener { if (dialog === next) dialog = null }
        next.show()
    }
    private fun openMicrophoneSettings() {
        if (closed || busy) return
        runCatching { activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${activity.packageName}"))) }
            .onFailure { NativeToast.show(activity, t("无法打开系统设置", "Could not open system settings"), theme) }
    }
    fun refreshPlatformStatus() {
        if (closed) return
        val allowed = ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        micGate?.visibility = if (allowed) View.GONE else View.VISIBLE
        permissionRow?.bindValue(if (allowed) t("已开启", "Allowed") else t("前往授权", "Grant access"),
            if (!allowed) theme.danger else if (theme.canvas == android.graphics.Color.BLACK) 0xff4ade80.toInt() else 0xff15803d.toInt())
    }
    private fun bindEngines() {
        val traditional = snapshot?.preferences?.let { it.pipelineMode == "traditional" && !it.multimodalEnabled } ?: true
        localChoice?.bindChoice(traditional && localRead && activeModel != null)
        apiChoice?.bindChoice(traditional && localRead && activeModel == null && channelsLoaded &&
            asrChannels.firstOrNull { it.enabled }?.let { it.provider !in setOf("sherpa-onnx-local", "sherpa-onnx", "apple-speech") } == true)
    }
    private fun refreshModels(checked: Boolean = false) {
        if (closed || modelReading) return
        if ("get_native_local_models" !in caps.commands) { renderResources(); return }
        modelReading = true; renderResources()
        gateway.invoke(scope, "get_native_local_models", decode = { raw ->
            val data = raw as JSONObject
            Triple(NativeScreenData.localModels(data.getJSONArray("models")),
                if (data.isNull("activeModel")) null else data.getString("activeModel"), data.optJSONObject("download")?.optString("phase"))
        }) { result ->
            if (closed) return@invoke
            modelReading = false
            result.fold({ (models, active, phase) ->
                localModels = models; activeModel = active; downloadPhase = phase; localRead = true; modelFailure = false
                if (checked) NativeToast.show(activity, t("模型状态已更新", "Model status updated"), theme)
            }, { localRead = false; modelFailure = true; localModels = emptyList(); activeModel = null })
            bindEngines(); renderResources()
        }
    }
    private fun renderResources() {
        val group = resources ?: return
        group.clearRows()
        val model = localModels.firstOrNull { it.modelId == activeModel }
        val title = t("本地识别模型", "Local recognition model")
        val detail = when {
            modelReading -> t("正在检查模型状态…", "Checking model status…")
            modelFailure -> t("无法读取模型状态，请重试", "Could not read model status; retry")
            "get_native_local_models" !in caps.commands -> t("此版本仅支持查看模型目录", "This version only supports a read-only model catalog")
            downloadPhase == "failed" -> t("本地模型准备失败，可重试下载", "Local model preparation failed; retry the download")
            downloadPhase in setOf("downloading", "cancelling") -> t("正在下载模型，请在模型管理页查看进度", "Model download in progress; view progress in model management")
            model != null && !model.installed -> t("已选模型文件缺失，请重新下载", "Selected model files are missing; download again")
            model?.installed == true -> model.displayName + " · " + t("本地模型已就绪", "Local model ready")
            localModels.any { it.installed } -> t("已有本地模型，尚未启用", "Local models available; not selected")
            else -> t("待下载本地模型", "Local model download required")
        }
        val cardRow = LinearLayout(activity).apply {
            orientation = if (activity.resources.configuration.fontScale >= 1.3f) VERTICAL else HORIZONTAL
            gravity = android.view.Gravity.CENTER_VERTICAL
            setPadding(activity.dp(16), activity.dp(12), activity.dp(16), activity.dp(12))
        }
        val labels = MainUiViews.column(activity).apply {
            addView(MainUiViews.text(activity, title, 16f, theme.text, true))
            addView(MainUiViews.text(activity, detail, 13f, if (modelFailure || downloadPhase == "failed") theme.danger else theme.secondaryText))
        }
        cardRow.addView(labels, if (cardRow.orientation == HORIZONTAL) LayoutParams(0, -2, 1f) else LayoutParams(-1, -2))
        cardRow.addView(MainUiViews.action(activity, if (modelReading) t("检查中…", "Checking…") else t("检查模型", "Check model"), theme, false) {
            if (canAct()) refreshModels(checked = true)
        }.apply {
            isEnabled = !modelReading && "get_native_local_models" in caps.commands
            textSize = 13.5f; minWidth = activity.dp(84); minimumWidth = activity.dp(84)
            minHeight = activity.dp(48); minimumHeight = activity.dp(48)
            setPadding(activity.dp(13), 0, activity.dp(13), 0)
            stateListAnimator = null; elevation = 0f; translationZ = 0f
            background = android.graphics.drawable.InsetDrawable(
                ripple(if (modelReading) theme.canvas else theme.accentSoft, activity.dp(17f), theme.outline, theme.accent),
                0, activity.dp(7), 0, activity.dp(7))
        }, LayoutParams(-2, -2).apply { marginStart = activity.dp(8) })
        group.addControl(cardRow)
        row(group, t("管理本地语音模型", "Manage Sherpa models"), detail = t("下载、检查、切换与清理", "Downloads, checks, selection and cleanup")) { open(Page.LOCAL_MODELS, null) }
    }
    private fun ensureTraditional(): Boolean {
        if (canChoosePipeline && snapshot == null) {
            NativeToast.show(activity, t("处理方式尚未确认，请重新进入此页", "Pipeline status is unconfirmed. Reopen this page."), theme)
            return false
        }
        val prefs = snapshot?.preferences
        if (prefs != null && (prefs.pipelineMode != "traditional" || prefs.multimodalEnabled)) {
            NativeToast.show(activity, t("请先将处理方式切换为转写＋润色", "Switch the pipeline to Transcribe + polish first"), theme)
            return false
        }
        return true
    }
    private fun chooseModel() {
        if (modelReading || !ensureTraditional()) return
        val installed = localModels.filter { it.installed }
        val labels = installed.map { it.displayName }
        show(NativeSheetDialog.Builder(activity, theme).asSettingsPicker().setTitle(t("选择本地识别模型", "Choose local recognition model"))
            .setMessage(if (installed.isEmpty()) t("尚无已下载模型，请先下载。", "No downloaded models. Download one first.") else t("选择后自动保存；不会删除其他模型。", "Selection is saved automatically; other models are kept."))
            .apply { if (installed.isNotEmpty()) setSingleChoiceItems(labels.toTypedArray(), installed.indexOfFirst { it.modelId == activeModel }) { d, index ->
                d.dismiss()
                val model = installed[index]
                if (model.modelId != activeModel && !closed && !busy) activateModel(model)
            } }
            .setPositiveButton(t("管理模型", "Manage models")) { _, _ -> if (!closed && !busy) open(Page.LOCAL_MODELS, null) }
            .setNegativeButton(t("取消", "Cancel"), null).create())
    }
    private fun activateModel(model: NativeLocalModel) {
        if ("activate_native_model" !in caps.commands) {
            NativeToast.show(activity, t("此版本不支持切换模型", "Model selection is not supported in this version"), theme); return
        }
        busy = true
        gateway.invoke(scope, "activate_native_model", JSONObject().put("modelId", model.modelId), { it }) { result ->
            if (closed) return@invoke
            busy = false
            NativeToast.show(activity, if (result.isSuccess) t("模型已切换，正在核对状态", "Model selected; checking status") else t("切换未确认，正在核对状态", "Selection not confirmed; checking status"), theme)
            refreshModels()
        }
    }
    private fun chooseProvider() {
        if (!ensureTraditional()) return
        if (!channelsLoaded) { NativeToast.show(activity, t("提供商尚未就绪，请稍后重试", "Providers not loaded; try again shortly"), theme); return }
        val providers = asrChannels.filterNot { it.provider in setOf("sherpa-onnx-local", "sherpa-onnx", "apple-speech") }
        show(NativeSheetDialog.Builder(activity, theme).asSettingsPicker().setTitle(t("选择语音识别提供商", "Choose speech recognition provider"))
            .setMessage(t("选择已启用提供商作为首选；停用的提供商需先在下方配置中启用。", "Select an enabled provider as preferred. Enable disabled providers in their configuration first."))
            .apply { if (providers.isNotEmpty()) setSingleChoiceItems(providers.map { it.name + " · " + words.provider(it.provider) + if (!it.enabled) t(" · 已停用", " · Disabled") else "" }.toTypedArray(),
                providers.indexOfFirst { activeModel == null && it.enabled && it.id == asrChannels.firstOrNull { c -> c.enabled }?.id }) { d, index ->
                    d.dismiss(); preferProvider(providers[index])
                } }
            .setPositiveButton(t("添加提供商", "Add provider")) { _, _ -> if (!closed && !busy) open(Page.ASR_EDITOR, null) }
            .setNegativeButton(t("取消", "Cancel"), null).create())
    }
    private fun preferProvider(channel: NativeChannel) {
        if (closed || busy) return
        if (!channel.enabled || "reorder_channels" !in caps.commands) {
            NativeToast.show(activity, t("请先在提供商配置中启用并设为首选", "Enable and prefer this provider in its configuration"), theme); return
        }
        if (localRead && activeModel == null && channel.id == asrChannels.firstOrNull { it.enabled }?.id) return
        val command = NativeScreenData.channelCommand("asr", channel, NativeChannelAction.PREFER)
        busy = true
        gateway.invoke(scope, command.command, command.args, { it }) { result ->
            if (closed) return@invoke
            busy = false
            NativeToast.show(activity, if (result.isSuccess) t("已设为首选，正在核对状态", "Preferred provider saved; checking status") else t("保存未确认，正在核对状态", "Save not confirmed; checking status"), theme)
            channelsLoaded = false; bindEngines()
            speech.clearRows(); channels("asr", Page.ASR_EDITOR, speech)
            refreshModels()
        }
    }
    private fun addGroup(group: MainSettingsGroup) {
        addView(group, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
    }
    private fun row(group: MainSettingsGroup, title: String, value: String = "", detail: String = "", tap: () -> Unit) {
        group.addRow(MainSettingsRow(activity, title, value, detail, theme = theme, plain = true,
            onClick = { if (!closed && !busy && !hasModal) tap() }))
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
            if (kind == "asr") {
                asrChannels = page.items
                channelsLoaded = true
                bindEngines()
            }
            if (page.items.size < page.total) group.footer(t("仅显示前 100 个渠道。", "Showing the first 100 channels."))
            val preferred = page.items.firstOrNull { it.enabled }?.id
            page.items.forEach { channel ->
                val line = LinearLayout(activity).apply { orientation = HORIZONTAL; gravity = android.view.Gravity.CENTER_VERTICAL }
                val selected = channel.enabled && channel.id == preferred
                line.addView(MainSettingsRow(activity, channel.name, if (selected) "✓" else "", words.provider(channel.provider), theme = theme, plain = true, disclosure = false,
                    onClick = { if (canAct()) selectChannel(kind, channel) }), LayoutParams(0, -2, 1f))
                if (channel.provider !in setOf("sherpa-onnx-local", "sherpa-onnx", "apple-speech", "chatgpt_siwc", "codex_oauth")) {
                    line.addView(NativeGlyphButton(activity, SettingsGlyph.PENCIL, t("配置${channel.name}", "Configure ${channel.name}"), theme) { if (canAct()) editProvider(kind, channel.id) }, LayoutParams(activity.dp(44), activity.dp(44)))
                    if (kind == "asr" || page.items.size > 1) line.addView(NativeGlyphButton(activity, SettingsGlyph.CLOSE, t("删除${channel.name}", "Delete ${channel.name}"), theme) { if (canAct()) deleteProvider(kind, channel) }, LayoutParams(activity.dp(44), activity.dp(44)))
                }
                group.addControl(line)
            }
            row(group, t("+ 添加提供商", "+ Add provider")) { editProvider(kind, null) }
        }
    }
    fun editProvider(kind: String, id: String?) {
        if (closed || busy || hasModal) return
        lateinit var owner: NativeSheetDialog
        val next = NativeChannelEditorView(activity, gateway, caps, kind, id, theme) { if (!closed) owner.dismiss() }
        editor = next
        owner = NativeSheetDialog.Builder(activity, theme).asSettingsForm(tall = true)
            .setTitle(if (id != null) t("配置提供商", "Configure provider") else if (kind == "asr") t("添加语音识别提供商", "Add speech recognition provider") else t("添加文字处理提供商", "Add text processing provider"))
            .setView(next).setNegativeButton(t("关闭", "Close"), null).setPositiveButton(t("完成", "Done"), null).create()
        dialog = owner
        owner.setOnDismissListener {
            next.close(); if (editor === next) editor = null; if (dialog === owner) dialog = null
            if (!closed && developer && kind in setOf("asr", "llm")) { val group = if (kind == "asr") speech else language; group.clearRows(); channels(kind, if (kind == "asr") Page.ASR_EDITOR else Page.LLM_EDITOR, group) }
        }
        owner.show()
        owner.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener { next.save() }
        next.onValidityChanged = { valid ->
            owner.getButton(android.content.DialogInterface.BUTTON_POSITIVE).isEnabled = valid
            owner.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).isEnabled = !next.busy
            owner.setCancelable(!next.busy); owner.setCanceledOnTouchOutside(!next.busy)
        }
    }
    private fun selectChannel(kind: String, channel: NativeChannel) {
        if (!canAct()) return
        if (channel.provider in setOf("chatgpt_siwc", "codex_oauth")) {
            NativeToast.show(activity, t("此渠道绑定账户，当前原生界面仅供查看", "This login-bound channel is read-only in the native UI"), theme); return
        }
        if ("reorder_channels" !in caps.commands || (!channel.enabled && "set_channel_enabled" !in caps.commands)) return
        busy = true
        fun finish() {
            busy = false
            val group = if (kind == "asr") speech else language
            group.clearRows(); channels(kind, if (kind == "asr") Page.ASR_EDITOR else Page.LLM_EDITOR, group)
        }
        fun prefer() {
            val command = NativeScreenData.channelCommand(kind, channel.copy(enabled = true), NativeChannelAction.PREFER)
            gateway.invoke(scope, command.command, command.args, NativeScreenData::completedMutation) { result ->
                if (!closed) { if (result.isFailure) NativeToast.show(activity, t("保存未确认，请核对状态", "Save not confirmed; check status"), theme); finish() }
            }
        }
        if (channel.enabled) prefer() else gateway.invoke(scope, "set_channel_enabled", JSONObject().put("kind", kind).put("id", channel.id).put("enabled", true), NativeScreenData::completedMutation) { result ->
            if (!closed) { if (result.isSuccess) prefer() else finish() }
        }
    }
    private fun deleteProvider(kind: String, channel: NativeChannel) {
        if ("delete_channel" !in caps.commands) return
        // HTML dev-del removes the row directly; do not introduce a confirmation page.
        busy = true
        gateway.invoke(scope, "delete_channel", JSONObject().put("kind", kind).put("id", channel.id), NativeScreenData::completedMutation) { result ->
            if (!closed) {
                busy = false
                if (result.isFailure) NativeToast.show(activity, t("删除未确认，正在核对", "Deletion not confirmed; checking"), theme)
                val group = if (kind == "asr") speech else language; group.clearRows()
                channels(kind, if (kind == "asr") Page.ASR_EDITOR else Page.LLM_EDITOR, group)
            }
        }
    }
    private fun showPipeline(saved: NativeSettingsSnapshot): Boolean {
        snapshot = saved
        bindEngines()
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
    fun close() {
        closed = true; captureMenu.dismiss(); editor?.close(); editor = null; dialog?.dismiss(); dialog = null
        scope.close(); android.transition.TransitionManager.endTransitions(this)
    }
}
