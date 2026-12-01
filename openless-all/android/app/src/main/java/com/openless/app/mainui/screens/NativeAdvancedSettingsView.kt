package com.openless.app.mainui.screens

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.widget.LinearLayout
import com.openless.app.BuildConfig
import com.openless.app.OpenLessOverlayService
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

/** A support page with readable summaries and real destinations, never a host/API dump.
 * Reading or refreshing this page cannot change settings, request permission or start capture.
 */
internal class NativeAdvancedSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme, private val open: (Page) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private var closed = false
    private var epoch = 0L
    private var overlayRow: MainSettingsRow? = null
    private var microphoneRow: MainSettingsRow? = null
    private fun t(zh: String, en: String) = copy.text(zh, en)
    init {
        orientation = VERTICAL
        reload()
    }
    private fun group(zh: String, en: String) = MainSettingsGroup(activity, t(zh, en), theme).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
    }
    private fun row(group: MainSettingsGroup, title: String, value: String = "", detail: String = "",
                    glyph: SettingsGlyph = SettingsGlyph.SLIDERS, action: (() -> Unit)? = null): MainSettingsRow =
        MainSettingsRow(activity, title, value, detail, theme = theme, glyph = glyph,
            onClick = action?.let { callback -> ({ if (!closed) callback() }) }).also(group::addRow)
    private fun destination(page: Page, available: Boolean = true): (() -> Unit)? =
        if (available) ({ open(page) }) else null
    private val loading get() = t("正在读取…", "Loading…")
    private val unavailable get() = t("暂时无法读取，请刷新重试", "Unavailable; refresh to retry")
    private val unsupported get() = t("当前版本暂不支持", "Not available in this version")

    private fun reload() {
        if (closed) return
        val token = ++epoch
        removeAllViews()
        val models = group("语音与模型", "Speech configuration")
        val canEditModels = "list_channels" in caps.commands
        val pipeline = row(models, t("处理方式", "Processing mode"), loading,
            t("选择语音转写或音频模型，并管理提供商。", "Choose transcription or an audio model and manage providers."),
            SettingsGlyph.WAVE, destination(Page.CHANNELS, canEditModels))
        val asr = row(models, t("语音识别", "Speech recognition"), loading,
            glyph = SettingsGlyph.WAVE, action = destination(Page.CHANNELS, canEditModels))
        val llm = row(models, t("文字处理", "Text processing"), loading,
            glyph = SettingsGlyph.WAVE, action = destination(Page.CHANNELS, canEditModels))
        val omni = row(models, t("音频模型", "Audio model"), loading,
            glyph = SettingsGlyph.WAVE, action = destination(Page.CHANNELS, canEditModels))
        if ("get_credentials" in caps.commands) gateway.invoke(scope, "get_credentials", decode = NativeScreenData::credentials) { reply ->
            if (closed || token != epoch) return@invoke
            val status = reply.getOrNull()
            fun configured(value: Boolean?) = when (value) {
                true -> t("已配置", "Configured")
                false -> t("尚未配置", "Not configured")
                null -> unavailable
            }
            pipeline.bindValue(status?.let { words.pipeline(it.pipelineMode) } ?: unavailable)
            asr.bindValue(configured(status?.asrConfigured))
            llm.bindValue(configured(status?.llmConfigured))
            omni.bindValue(configured(status?.omniConfigured))
        } else listOf(pipeline, asr, llm, omni).forEach { it.bindValue(unsupported) }
        if ("get_native_local_models" in caps.commands || "list_local_models" in caps.commands)
            row(models, t("本地语音模型", "Local speech models"), if ("get_native_local_models" in caps.commands)
                t("管理模型", "Manage models") else t("查看模型目录", "View model catalog"),
                glyph = SettingsGlyph.WAVE, action = destination(Page.LOCAL_MODELS))
        models.footer(t("仅检查配置是否齐全，不会发送录音或测试网络。连接测试请进入对应提供商；未使用的处理方式无需配置。",
            "These checks do not send audio or test the network. Test connections in the provider editor. Unused processing modes do not need configuration."))

        val input = group("录音与输入", "Recording and input")
        microphoneRow = row(input, t("麦克风权限", "Microphone permission"), glyph = SettingsGlyph.WAVE,
            action = {
                runCatching { activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:${activity.packageName}"))) }.onFailure {
                    NativeToast.show(activity, t("无法打开应用设置", "Could not open app settings"), theme)
                }
            })
        if (caps.overlay) overlayRow = row(input, t("悬浮球", "Floating overlay"), glyph = SettingsGlyph.KEYBOARD,
            action = destination(Page.INPUT)) else overlayRow = null
        row(input, t("输入法与系统权限", "Keyboard and system permissions"), t("检查与管理", "Review settings"),
            t("管理输入法、无障碍服务和后台运行权限。", "Manage the keyboard, accessibility and background permissions."),
            SettingsGlyph.KEYBOARD, destination(Page.INPUT))
        refreshPlatformStatus()
        input.footer(t("检查不会启动录音，也不会自动授权。系统权限需在你打开设置后手动确认。",
            "Checks never start recording or grant permissions. Review and confirm permissions in system settings."))

        val privacy = group("数据与隐私", "Data and privacy")
        val canReadSettings = "get_settings_snapshot" in caps.commands
        val retention = row(privacy, t("历史记录", "History retention"), if (canReadSettings) loading else unsupported,
            glyph = SettingsGlyph.SHIELD, action = destination(Page.PRIVACY, canReadSettings))
        val audio = row(privacy, t("调试录音", "Debug recordings"), if (canReadSettings) loading else unsupported,
            glyph = SettingsGlyph.SHIELD, action = destination(Page.PRIVACY, canReadSettings))
        if (canReadSettings) gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { reply ->
            if (closed || token != epoch) return@invoke
            val prefs = reply.getOrNull()?.preferences
            retention.bindValue(prefs?.let { words.retention(it.retentionDays) } ?: unavailable)
            audio.bindValue(prefs?.let { if (it.debugAudio) t("保留录音", "Retaining audio") else t("不保留录音", "Not retaining audio") } ?: unavailable)
        }
        privacy.footer(t("调试录音包含你的声音，仅建议在排查问题时保留。调整保留期限前请留意旧记录。",
            "Debug recordings contain your voice; retain them only for troubleshooting. Review old records before changing retention."))

        val about = group("应用信息", "About the app")
        row(about, t("应用版本", "App version"), BuildConfig.VERSION_NAME.substringBefore('+'))
        val connection = row(about, t("数据服务", "Data service"), loading)
        if ("get_host_port_status" in caps.commands) gateway.invoke(scope, "get_host_port_status", decode = {
            check((it as JSONObject).getInt("schemaVersion") == 1)
        }) { result ->
            if (closed || token != epoch) return@invoke
            connection.bindValue(if (result.isSuccess) t("已连接", "Connected") else t("连接暂不可用", "Connection unavailable"))
        } else connection.bindValue(unsupported)
        about.footer(t("数据服务连接正常不代表模型连接测试通过。此页不会显示密钥、内部编号或诊断日志。",
            "A data service connection is not a model connection test. Keys, internal IDs and diagnostic logs are not displayed here."))
        val checks = group("状态检查", "Status checks")
        row(checks, t("刷新检查", "Refresh checks"), detail = t("重新读取配置与系统权限，不会修改设置。", "Reload configuration and permissions without changing settings."), action = ::reload)
    }
    fun refreshPlatformStatus() {
        if (closed) return
        microphoneRow?.bindValue(if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED)
            t("已允许", "Allowed") else t("未允许", "Not allowed"))
        overlayRow?.bindValue(when {
            !runCatching { Settings.canDrawOverlays(activity) }.getOrDefault(false) -> t("需要系统授权", "System permission required")
            OpenLessOverlayService.isOverlayVisible() -> t("已显示", "Visible")
            else -> t("未显示", "Hidden")
        })
    }
    fun close() { closed = true; scope.close() }
}
