package com.openless.app.mainui.screens

import android.app.Activity
import android.text.InputType
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Dedicated ASR/LLM form. All test traffic uses saved, channel-scoped credentials via Core. */
internal class NativeChannelEditorView(
    private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val kind: String,
    private val channelId: String?, private val theme: MainUiTheme,
    private val goBack: () -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val form = MainUiViews.column(activity)
    private val status = MainUiViews.text(activity, "", 14f, theme.secondaryText)
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private val secrets = mutableListOf<NativeTextField>()
    private val buttons = mutableListOf<View>()
    private var closed = false
    private val omni get() = kind == "omni"
    private var activeOmni: String? = null
    private var dialog: NativeSheetDialog? = null
    private var unconfirmed = false
    val hasModal get() = dialog?.isShowing == true
    var busy = false
        private set
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private fun kindArgs() = JSONObject().put("kind", kind)
    private fun idArgs(id: String) = kindArgs().put("id", id)
    init {
        orientation = VERTICAL
        addView(form, LayoutParams(-1, -2))
        addView(status, LayoutParams(-1, -2))
        start()
    }
    fun close() {
        closed = true
        scope.close()
        dialog?.dismiss(); dialog = null
        buttons.filterIsInstance<NativeOptionPicker>().forEach { it.closeSheet() }
        secrets.forEach { it.text.clear() }; secrets.clear()
    }
    private fun busy(value: Boolean) {
        busy = value
        buttons.forEach { it.isEnabled = !value && !unconfirmed }
    }
    private fun <T> request(command: String, args: JSONObject, decode: (Any) -> T, done: (Result<T>) -> Unit) {
        if (closed) return
        if (command !in caps.commands) { done(Result.failure(IllegalStateException("Unavailable"))); return }
        gateway.invoke(scope, command, args, decode) { if (!closed) done(it) }
    }
    private fun readFailure() {
        busy(false)
        status.text = t("无法读取渠道配置，尚未修改数据。", "Could not read configuration. Nothing was changed.")
        button(form, t("重试读取", "Retry loading"), ::start)
    }
    private fun start() {
        form.removeAllViews(); buttons.clear(); busy(true)
        status.text = t("正在读取渠道…", "Loading channels…")
        request("list_provider_descriptors", kindArgs(), NativeScreenData::providerDescriptors) { response ->
            val providers = response.getOrNull() ?: return@request readFailure()
            if (omni) {
                val provider = providers.firstOrNull { it.providerType == channelId } ?: return@request readFailure()
                request("get_native_omni_status", JSONObject(), { (it as JSONObject).getString("activeOmniProvider") }) { current ->
                    activeOmni = current.getOrNull() ?: return@request readFailure()
                    request("get_native_channel_fields", idArgs(provider.providerType), { it as JSONObject }) { fields ->
                        val values = fields.getOrNull()
                        if (values == null) readFailure()
                        else showForm(providers, NativeChannel(provider.providerType, provider.providerType, provider.providerType, true), values)
                    }
                }
            } else if (channelId == null) showForm(providers.filter(::canCreate), null, null)
            else request("list_channels", kindArgs(), NativeScreenData::channels) channels@{ list ->
                val channel = list.getOrNull()?.items?.firstOrNull { it.id == channelId }
                    ?: return@channels readFailure()
                if (channel.provider in setOf("chatgpt_siwc", "codex_oauth")) {
                    busy(false)
                    status.text = t("此渠道绑定账户，原生版暂不支持修改。", "This login-bound channel cannot be edited in the native app yet.")
                    return@channels
                }
                request("get_native_channel_fields", idArgs(channel.id), { it as JSONObject }) { fields ->
                    val values = fields.getOrNull()
                    if (values == null && "get_native_channel_fields" in caps.commands) readFailure()
                    else showForm(providers, channel, values)
                }
            }
        }
    }
    private fun canCreate(p: NativeProviderDescriptor) = p.authRequirement.lowercase() !in setOf("siwc", "oauth") &&
        p.providerType !in setOf("chatgpt_siwc", "codex_oauth", "apple-speech") &&
        !p.providerType.startsWith("local-") && !p.providerType.startsWith("experimental-") &&
        !p.providerType.startsWith("foundry-") && p.providerType != "sherpa-onnx-local"

    private fun input(label: String, hintText: String = "", secret: Boolean = false, url: Boolean = false): NativeTextField =
        NativeTextField(activity, theme).apply {
            hint = hintText.ifBlank { label }; contentDescription = label
            minimumHeight = activity.dp(48)
            isSaveEnabled = false
            setSingleLine(true)
            inputType = InputType.TYPE_CLASS_TEXT or when {
                secret -> InputType.TYPE_TEXT_VARIATION_PASSWORD
                url -> InputType.TYPE_TEXT_VARIATION_URI
                else -> InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            }
            if (secret) secrets += this
        }
    private fun button(parent: LinearLayout, label: String, click: () -> Unit) {
        val action = MainUiViews.action(activity, label, theme, false) { if (!busy && !closed && !unconfirmed) click() }
        buttons += action
        parent.addView(action, LayoutParams(-1, -2).apply { topMargin = activity.dp(8) })
    }
    private fun showForm(providers: List<NativeProviderDescriptor>, channel: NativeChannel?, values: JSONObject?) {
        busy(false); status.text = ""
        if (channel == null && providers.isEmpty()) {
            status.text = t("没有可配置的提供商。", "No providers are available for configuration.")
            return
        }
        val providerCard = MainUiViews.card(activity, theme)
        form.addView(providerCard, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        providerCard.addView(MainUiViews.text(activity, t("提供商", "Provider"), 17f, theme.text, true))
        val name = input(t("显示名称", "Display name"))
        name.setText(channel?.name.orEmpty())
        val fieldsCard = MainUiViews.card(activity, theme)
        val fieldsBody = MainUiViews.column(activity)
        fieldsCard.addView(MainUiViews.text(activity, t("连接配置", "Connection settings"), 17f, theme.text, true))
        fieldsCard.addView(fieldsBody)
        var descriptor = channel?.let { c -> providers.firstOrNull { it.providerType == c.provider } } ?: providers.firstOrNull()
        var providerId = channel?.provider ?: descriptor?.providerType.orEmpty()
        var fields = emptyList<Pair<NativeCredentialField, NativeTextField>>()
        fun chooseModel(field: NativeTextField, options: List<String>) {
            if (options.isEmpty()) {
                status.text = t("没有可选模型，可以手动输入。", "No models returned. You can enter a model manually.")
                return
            }
            var selected = options.indexOf(field.text.toString())
            dialog = NativeSheetDialog.Builder(activity, theme).setTitle(t("选择模型", "Choose model"))
                .setSingleChoiceItems(options.toTypedArray(), selected) { _, index -> selected = index }
                .setNegativeButton(t("取消", "Cancel"), null)
                .setPositiveButton(t("完成", "Done")) { _, _ ->
                    if (!closed && selected in options.indices) field.setText(options[selected])
                }.show()
        }
        val modelActions = mutableListOf<View>()
        fun bindFields() {
            buttons.removeAll(modelActions.toSet()); modelActions.clear()
            secrets.forEach { it.text.clear() }; secrets.clear()
            fieldsBody.removeAllViews()
            val candidate = channel ?: NativeChannel("draft", "", providerId, false)
            fields = NativeScreenData.editorCredentialFields(kind, candidate).map { field ->
                val fieldLabel = words.field(field.account, field.label)
                val endpoint = field.account.endsWith(".endpoint")
                val model = field.account in setOf("asr.model", "ark.model_id", "omni.model")
                val hint = when {
                    field.secret && channel != null -> t("${fieldLabel}（留空保留）", "${fieldLabel} (leave blank to keep)")
                    endpoint -> descriptor?.defaultEndpoint.orEmpty()
                    model -> descriptor?.defaultModel.orEmpty()
                    else -> ""
                }
                fieldsBody.addView(MainUiViews.text(activity, fieldLabel, 13f, theme.secondaryText))
                val fieldView = input(fieldLabel, hint, field.secret, endpoint)
                if (!field.secret && values != null) {
                    val key = if (endpoint) "endpoint" else "model"
                    if (!values.isNull(key)) fieldView.setText(values.optString(key))
                }
                if (channel == null && !field.secret) fieldView.setText(when {
                    endpoint -> descriptor?.defaultEndpoint.orEmpty()
                    model -> descriptor?.defaultModel.orEmpty()
                    else -> ""
                })
                fieldsBody.addView(fieldView)
                if (field.secret) {
                    val reveal = MainUiViews.action(activity, t("显示密钥", "Show key"), theme, false) {
                        val showing = fieldView.transformationMethod == null
                        fieldView.transformationMethod = if (showing) android.text.method.PasswordTransformationMethod.getInstance() else null
                        fieldView.setSelection(fieldView.text.length)
                    }
                    fieldsBody.addView(reveal)
                }
                field to fieldView
            }
            val field = fields.firstOrNull { it.first.account in setOf("asr.model", "ark.model_id", "omni.model") }?.second
            if (field != null) {
                val presets = (listOfNotNull(descriptor?.defaultModel) + descriptor?.staticModels.orEmpty()).distinct()
                val before = buttons.size
                if (presets.isNotEmpty()) button(fieldsBody, t("模型预设", "Model presets")) { chooseModel(field, presets) }
                if (channel != null && (!omni || activeOmni == channel.id) && "list_provider_models" in caps.commands) {
                    button(fieldsBody, t("获取模型", "Fetch models")) {
                        busy(true); status.text = t("正在读取已保存渠道的模型…", "Loading models from saved configuration…")
                        request("list_provider_models", idArgs(channel.id), NativeScreenData::listModels) { result ->
                            busy(false); status.text = ""
                            result.fold({ chooseModel(field, it) }, {
                                status.text = t("无法获取模型。请检查已保存的地址与密钥，或手动输入。", "Could not fetch models. Check saved URL and token, or enter a model manually.")
                            })
                        }
                    }
                }
                modelActions += buttons.drop(before)
            }
        }
        if (channel == null) {
            val picker = NativeOptionPicker(activity, t("提供商类型", "Provider type"), providers.map { words.provider(it.providerType) }, theme) { position ->
                if (!busy && !closed && providerId != providers[position].providerType) {
                    descriptor = providers[position]
                    providerId = providers[position].providerType
                    bindFields()
                }
            }.also { buttons += it }
            providerCard.addView(picker)
        } else providerCard.addView(MainUiViews.text(activity, words.provider(providerId), 16f, theme.secondaryText))
        if (!omni) providerCard.addView(name)
        form.addView(fieldsCard)
        form.addView(MainUiViews.text(activity, t("密钥不会回显，留空可保留。获取模型和连接测试使用已保存的配置；修改后请先保存。", "Saved keys are never displayed; leave blank to keep them. Model lookup and connection tests use saved settings. Save edits first."), 13f, theme.secondaryText),
            LayoutParams(-1, -2).apply { topMargin = activity.dp(10); bottomMargin = activity.dp(6) })
        bindFields()
        button(form, t("保存配置", "Save configuration")) {
            val label = name.text.toString().trim()
            if (label.isEmpty()) { name.error = t("请输入名称", "Enter a name"); return@button }
            val missing = fields.firstOrNull { (field, view) ->
                !field.secret && view.text.toString().isBlank()
            }
            if (missing != null) {
                missing.second.error = t("请填写地址与模型", "Enter the endpoint and model")
                return@button
            }
            val edits = fields.mapNotNull { (field, view) ->
                view.text.toString().trim().takeIf { it.isNotEmpty() }?.let { field to it }
            }
            val invalid = edits.firstOrNull { (field, value) -> field.account.endsWith(".endpoint") && !NativeScreenData.validProviderEndpoint(value, allowWebSocket = kind == "asr") }
            if (invalid != null) {
                fields.first { it.first == invalid.first }.second.error = t("地址必须使用安全协议或本机 HTTP，且不能包含用户信息、查询或片段", "Use a secure scheme or localhost HTTP without user info, query or fragment")
                return@button
            }
            val commands = listOfNotNull(if (channel == null) "create_channel" else if (label != channel.name) "rename_channel" else null,
                "set_credential".takeIf { edits.isNotEmpty() })
            if (commands.any { it !in caps.commands }) {
                status.text = t("此宿主不支持所需保存操作。", "This host lacks a required save operation."); return@button
            }
            busy(true); status.text = t("正在保存…", "Saving…")
            val selectedProvider = providerId
            fun saveFields(id: String) {
                val bound = NativeChannel(id, label, selectedProvider, channel?.enabled ?: false)
                fun next(index: Int) {
                    if (index == edits.size) { secrets.forEach { it.text.clear() }; busy(false); goBack(); return }
                    val (field, value) = edits[index]
                    val args = JSONObject().put("kind", kind).put("account", field.account).put("provider", bound.id).put("value", value)
                    request("set_credential", args, { check(it is JSONObject); Unit }) { result ->
                        if (result.isSuccess) next(index + 1) else uncertainSave()
                    }
                }
                next(0)
            }
            if (channel == null) request("create_channel", kindArgs().put("providerType", selectedProvider).put("name", label), { (it as String).also { id -> check(id.isNotBlank()) } }) { result ->
                result.fold(::saveFields) { uncertainSave() }
            } else if (label != channel.name) request("rename_channel", idArgs(channel.id).put("name", label), NativeScreenData::completedMutation) { result ->
                if (result.isSuccess) saveFields(channel.id) else uncertainSave()
            } else saveFields(channel.id)
        }
        if (channel != null) {
            if (omni && activeOmni != channel.id && "set_native_omni_provider" in caps.commands) {
                button(form, t("设为当前使用", "Use this Omni provider")) {
                    busy(true)
                    request("set_native_omni_provider", idArgs(channel.id), { check((it as JSONObject).getString("activeOmniProvider") == channel.id) }) { reply ->
                        if (reply.isSuccess) { busy(false); goBack() } else uncertainSave()
                    }
                }
                form.addView(MainUiViews.text(activity, t("设为当前使用后可测试已保存配置及获取远程模型。", "Select this provider to test saved settings and fetch its remote model list."), 14f, theme.secondaryText))
            }
            if (omni && activeOmni == channel.id) form.addView(MainUiViews.text(activity,
                t("当前使用", "Current Omni provider"), 14f, theme.accent, true))
            if ((!omni || activeOmni == channel.id) && "validate_native_channel" in caps.commands) button(form, t("测试已保存配置", "Test saved configuration")) {
                busy(true); status.text = t("正在连接提供商…", "Connecting to provider…")
                request("validate_native_channel", idArgs(channel.id), { it as JSONObject }) { reply ->
                    busy(false)
                    val value = reply.getOrNull()
                    status.text = if (value?.optBoolean("ok") == true) t("连接成功 · ${value.optLong("latencyMs")}ms", "Connection succeeded · ${value.optLong("latencyMs")}ms")
                    else t("连接失败或无法确认。请检查已保存的地址、模型与凭据。", "Connection failed or could not be confirmed. Check the saved URL, model and credentials.")
                }
            }
            if (!omni && channel.enabled && "reorder_channels" in caps.commands) button(form, t("设为首选渠道", "Use as preferred channel")) {
                val command = NativeScreenData.channelCommand(kind, channel, NativeChannelAction.PREFER)
                mutate(command.command, command.args)
            }
            if (!omni && "set_channel_enabled" in caps.commands) button(form, if (channel.enabled) t("停用渠道", "Disable channel") else t("启用渠道", "Enable channel")) {
                mutate("set_channel_enabled", idArgs(channel.id).put("enabled", !channel.enabled))
            }
            if (!omni && "delete_channel" in caps.commands) button(form, t("删除渠道", "Delete channel")) {
                dialog = NativeSheetDialog.Builder(activity, theme).setMessage(t("删除该渠道及保存的凭据？", "Delete this channel and its saved credentials?"))
                    .setNegativeButton(t("取消", "Cancel"), null)
                    .setPositiveButton(t("删除", "Delete")) { _, _ -> mutate("delete_channel", idArgs(channel.id)) }.show()
            }
        }
    }
    private fun mutate(command: String, args: JSONObject) {
        if (busy || closed || unconfirmed) return
        busy(true)
        request(command, args, NativeScreenData::completedMutation) { result ->
            if (result.isSuccess) { busy(false); goBack() } else uncertainSave()
        }
    }
    private fun uncertainSave() {
        unconfirmed = true
        secrets.forEach { it.text.clear() }
        busy(false)
        status.text = t("未能确认全部保存，可能已有字段写入。请返回列表检查，不会自动重试。", "Save could not be fully confirmed. Some fields may have been saved. Return to the list to check; nothing is retried automatically.")
    }
}
