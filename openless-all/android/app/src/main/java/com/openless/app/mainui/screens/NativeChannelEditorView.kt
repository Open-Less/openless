package com.openless.app.mainui.screens

import android.app.Activity
import android.content.DialogInterface
import android.text.InputType
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** devAddProvider form. The sheet owns dismissal; only confirmed writes close it. Secrets never enter saved state. */
internal class NativeChannelEditorView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val kind: String, private val channelId: String?,
    private val theme: MainUiTheme, private val goBack: () -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private val menu = NativeSettingsMenu(activity, theme)
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText).apply {
        setPadding(0, activity.dp(8), 0, 0)
    }
    private val form = MainUiViews.column(activity)
    private val secrets = mutableListOf<NativeTextField>()
    private var closed = false
    private var uncertain = false
    private var submit: (() -> Unit)? = null
    private var valid = false
    var onValidityChanged: ((Boolean) -> Unit)? = null
        set(value) { field = value; value?.invoke(valid) }
    val hasModal get() = menu.isShowing
    var busy = false; private set
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private fun args() = JSONObject().put("kind", kind)
    init { orientation = VERTICAL; addView(form); addView(status); load() }
    fun close() { closed = true; menu.dismiss(); scope.close(); secrets.forEach { it.text.clear() }; secrets.clear() }
    fun save() { if (!closed && !busy && !uncertain) submit?.invoke() }
    private fun <T> request(command: String, args: JSONObject, decode: (Any) -> T, done: (Result<T>) -> Unit) {
        if (closed) return
        if (command !in caps.commands) { done(Result.failure(IllegalStateException("Unsupported"))); return }
        gateway.invoke(scope, command, args, decode) { if (!closed) done(it) }
    }
    private fun load() {
        busy = true; onValidityChanged?.invoke(false)
        status.text = t("正在读取提供商…", "Loading providers…")
        request("list_provider_descriptors", args(), NativeScreenData::providerDescriptors) providers@{ result ->
            val providers = result.getOrNull()?.filter { it.authRequirement.lowercase() !in setOf("siwc", "oauth") && it.providerType !in setOf("chatgpt_siwc", "codex_oauth", "apple-speech", "sherpa-onnx-local") && !it.providerType.startsWith("experimental-") && !it.providerType.startsWith("foundry-") }
            if (providers.isNullOrEmpty()) return@providers failedRead()
            if (channelId == null) bind(providers.filterNot { it.providerType.startsWith("local-") }, null, null)
            else if (kind == "omni") request("get_native_channel_fields", args().put("id", channelId), { it as JSONObject }) { fields ->
                fields.fold({ bind(providers.filter { p -> p.providerType == channelId }, NativeChannel(channelId, channelId, channelId, true), it) }, { failedRead() })
            } else request("list_channels", args(), NativeScreenData::channels) channels@{ reply ->
                val channel = reply.getOrNull()?.items?.firstOrNull { it.id == channelId } ?: return@channels failedRead()
                request("get_native_channel_fields", args().put("id", channel.id), { it as JSONObject }) { fields ->
                    fields.fold({ bind(providers, channel, it) }, { failedRead() })
                }
            }
        }
    }
    private fun failedRead() {
        busy = false; status.text = t("无法读取配置，尚未修改数据。请关闭后重试。", "Could not read configuration. Nothing changed. Close and retry.")
        onValidityChanged?.invoke(false)
    }
    private fun label(text: String, hint: String = ""): LinearLayout = LinearLayout(activity).apply {
        orientation = VERTICAL
        addView(MainUiViews.text(activity, text, 13f, theme.text, true), LayoutParams(-1, -2))
        if (hint.isNotEmpty()) addView(MainUiViews.text(activity, hint, 12f, theme.secondaryText), LayoutParams(-1, -2).apply { topMargin = activity.dp(3) })
    }
    private fun field(label: String, secret: Boolean = false): NativeTextField = NativeTextField(activity, theme).apply {
        contentDescription = label; hint = label; isSaveEnabled = false; setSingleLine(true)
        inputType = InputType.TYPE_CLASS_TEXT or if (secret) InputType.TYPE_TEXT_VARIATION_PASSWORD else InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        minimumHeight = activity.dp(48); textSize = 14.5f
        background = ripple(theme.surface, activity.dp(14f), theme.outline, theme.accent)
        setPadding(activity.dp(12), activity.dp(8), activity.dp(12), activity.dp(8))
        if (secret) secrets += this
    }
    private fun bind(providers: List<NativeProviderDescriptor>, channel: NativeChannel?, values: JSONObject?) {
        if (providers.isEmpty()) { failedRead(); return }
        busy = false; status.text = ""; form.removeAllViews()
        val existing = providers.firstOrNull { it.providerType == channel?.provider }
        if (channel != null && existing == null) { failedRead(); return }
        var descriptor = existing ?: providers.first()
        val picker = MainUiViews.column(activity, 14).apply {
            background = ripple(theme.surface, activity.dp(16f), theme.outline, theme.accent)
            minimumHeight = activity.dp(50)
            contentDescription = t("选择提供商", "Choose provider")
        }
        val name = MainUiViews.text(activity, "", 15.5f, theme.text, true)
        val code = MainUiViews.text(activity, "", 12f, theme.secondaryText)
        picker.addView(name); picker.addView(code)
        form.addView(label(t("提供商", "Provider")))
        form.addView(picker, LayoutParams(-1, -2).apply { topMargin = activity.dp(6); bottomMargin = activity.dp(12) })
        val guidance = MainUiViews.text(activity, "", 13f, theme.secondaryText)
        form.addView(guidance, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        val fields = MainUiViews.column(activity)
        form.addView(fields, LayoutParams(-1, -2))
        var inputs = emptyList<Pair<NativeCredentialField, NativeTextField>>()
        fun validate(): Boolean {
            val endpoint = inputs.firstOrNull { it.first.account.endsWith(".endpoint") }?.second?.text.toString().trim()
            val keyOptional = NativeScreenData.optionalProviderKey(descriptor, endpoint)
            val ok = !busy && !uncertain && inputs.isNotEmpty() && inputs.all { (f, view) ->
                val value = view.text.toString().trim()
                when { f.secret -> channel != null || keyOptional || value.isNotEmpty(); f.account.endsWith(".endpoint") -> NativeScreenData.validProviderEndpoint(value, descriptor); else -> value.isNotEmpty() }
            }
            valid = ok; onValidityChanged?.invoke(ok)
            return ok
        }
        fun build(initial: Boolean) {
            secrets.forEach { it.text.clear() }; secrets.clear(); fields.removeAllViews()
            name.text = words.provider(descriptor.providerType) + if (channel == null) "  ⌄" else ""
            code.text = descriptor.defaultModel.orEmpty()
            code.visibility = if (code.text.isEmpty()) View.GONE else View.VISIBLE
            guidance.text = if (descriptor.providerType == "lmstudio")
                t("连接电脑上的 LM Studio 服务，不会在手机内运行语言模型。填写手机可访问的局域网地址（如 http://192.168.1.10:1234/v1）和已加载的模型 ID；localhost 指手机自身。API Key 可选。",
                    "Connect to LM Studio on your computer; this does not run a language model on the phone. Use a LAN address reachable from the phone (e.g. http://192.168.1.10:1234/v1) and the loaded model ID. localhost means this phone. API Key is optional.")
            else t("配置会加密保存在本机。留空密钥可保留已保存值；保存不会自动测试网络连接。",
                "Configuration is encrypted on this device. Leave a saved key blank to keep it. Saving does not test the network.")
            val candidate = channel ?: NativeChannel("draft", "", descriptor.providerType, false)
            // API Key, model, Base URL follow the HTML field order; vendor-specific credentials remain explicit.
            val definitions = NativeScreenData.editorCredentialFields(kind, candidate)
                .filter { it.secret || kind != "asr" || descriptor.authRequirement !in setOf("volcengine", "xfyun", "tencent_cloud") }
                .sortedBy { when { it.secret -> 0; it.account.endsWith(".endpoint") -> 2; else -> 1 } }
            inputs = definitions.map { definition ->
                val title = if (definition.account.endsWith(".endpoint")) t("接口地址（Base URL）", "Base URL") else if (!definition.secret) t("模型名称", "Model name") else words.field(definition.account, definition.label)
                val body = MainUiViews.column(activity)
                body.addView(label(title, if (definition.secret) {
                    if (descriptor.authRequirement.lowercase() in setOf("endpoint_model_optional_api_key", "api_key_unless_custom_endpoint"))
                        t("自定义端点可不填；已有密钥留空保留", "Optional for custom endpoints; leave blank to keep a saved key")
                    else t("仅存于本机钥匙库", "Stored in local keystore")
                } else ""))
                val view = field(title, definition.secret)
                if (definition.secret && channel != null) view.hint = t("留空保留已保存密钥", "Leave blank to keep saved key")
                if (!definition.secret) {
                    val key = if (definition.account.endsWith(".endpoint")) "endpoint" else "model"
                    val fallback = if (key == "endpoint") descriptor.defaultEndpoint.orEmpty() else descriptor.defaultModel.orEmpty()
                    view.setText(if (initial && values != null && !values.isNull(key)) values.optString(key) else fallback)
                    if (key == "endpoint") view.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
                }
                if (definition.secret) {
                    val box = LinearLayout(activity).apply { orientation = HORIZONTAL; gravity = android.view.Gravity.CENTER_VERTICAL; background = rounded(theme.surface, activity.dp(14f), theme.outline) }
                    view.background = null; box.addView(view, LayoutParams(0, -2, 1f))
                    box.addView(MainUiViews.action(activity, t("显示", "Show"), theme, false) {
                        val showing = view.transformationMethod == null
                        view.transformationMethod = if (showing) android.text.method.PasswordTransformationMethod.getInstance() else null
                        view.setSelection(view.text.length)
                        (box.getChildAt(1) as android.widget.Button).text = if (showing) t("显示", "Show") else t("隐藏", "Hide")
                    }.apply {
                        textSize = 12f; background = null
                        minWidth = activity.dp(54); minimumWidth = minWidth
                        setPadding(activity.dp(8), 0, activity.dp(8), 0)
                        setSingleLine(true)
                    }, LayoutParams(-2, -2))
                    body.addView(box, LayoutParams(-1, -2).apply { topMargin = activity.dp(6) })
                } else body.addView(view, LayoutParams(-1, -2).apply { topMargin = activity.dp(6) })
                view.addTextChangedListener(object : android.text.TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                    override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) { validate() }
                    override fun afterTextChanged(s: android.text.Editable?) = Unit
                })
                fields.addView(body, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
                definition to view
            }
            validate()
        }
        picker.setOnClickListener {
            if (!busy && !uncertain && !closed) menu.show(picker, providers.map { NativeSettingsMenu.Option(words.provider(it.providerType), listOfNotNull(it.defaultModel, it.defaultEndpoint?.removePrefix("https://")).filter(String::isNotBlank).joinToString(" · ")) }, providers.indexOf(descriptor), true,
                t("选择提供商", "Choose provider")) { index -> descriptor = providers[index]; build(false) }
        }
        // Existing channel type cannot be changed by set_credential; do not silently save under the old type.
        if (channel != null) { picker.isEnabled = false; name.contentDescription = t("提供商类型不可更改", "Provider type cannot be changed") }
        build(true)
        submit = save@{
            if (!validate()) return@save
            val selected = descriptor.providerType
            val edits = inputs.mapNotNull { (definition, view) -> view.text.toString().trim().takeIf { it.isNotEmpty() }?.let { definition to it } }
            val commands = listOfNotNull("create_channel".takeIf { channel == null }, "set_credential".takeIf { edits.isNotEmpty() })
            if (commands.any { it !in caps.commands }) { status.text = t("当前宿主不支持保存，未更改配置", "Saving is not supported; configuration unchanged"); return@save }
            busy = true; onValidityChanged?.invoke(false); picker.isEnabled = false
            inputs.forEach { it.second.isEnabled = false }
            status.text = t("正在保存…", "Saving…")
            fun saveFields(id: String) {
                fun next(index: Int) {
                    if (index == edits.size) { busy = false; secrets.forEach { it.text.clear() }; goBack(); return }
                    val (definition, value) = edits[index]
                    request("set_credential", JSONObject().put("kind", kind).put("account", definition.account).put("provider", id).put("value", value), { check(it is JSONObject); Unit }) { result ->
                        if (result.isSuccess) next(index + 1) else uncertainSave()
                    }
                }
                next(0)
            }
            if (channel == null) request("create_channel", args().put("providerType", selected).put("name", words.provider(selected)), { (it as String).also { id -> check(id.isNotBlank()) } }) { result -> result.fold(::saveFields) { uncertainSave() } }
            else saveFields(channel.id)
        }
    }
    private fun uncertainSave() {
        uncertain = true; busy = false; onValidityChanged?.invoke(false)
        secrets.forEach { it.text.clear() }
        status.text = t("未能确认全部保存，可能已有字段写入。请关闭后核对，不会自动重试。", "Save not fully confirmed; some fields may have been written. Close and check. No automatic retry.")
    }
}
