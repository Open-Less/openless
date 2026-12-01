package com.openless.app.mainui.screens

import android.app.Activity
import android.provider.Settings
import android.widget.LinearLayout
import com.openless.app.BuildConfig
import com.openless.app.OpenLessOverlayService
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

/** Readable support checks, not an API catalog. No credential values or raw host prose cross into UI. */
internal class NativeAdvancedSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme, private val open: (Page) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val rows = MainUiViews.column(activity)
    private var closed = false
    private var epoch = 0L
    private var overlayRow: MainSettingsRow? = null
    private fun t(zh: String, en: String) = copy.text(zh, en)
    init {
        orientation = VERTICAL
        addView(rows)
        reload()
    }
    private fun group(title: String) = MainSettingsGroup(activity, title, theme).also {
        rows.addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
    }
    private fun row(group: MainSettingsGroup, title: String, value: String, detail: String = "", page: Page? = null): MainSettingsRow =
        MainSettingsRow(activity, title, value, detail, theme = theme,
            glyph = when (page) { Page.CHANNELS -> SettingsGlyph.WAVE; Page.INPUT -> SettingsGlyph.KEYBOARD; Page.PRIVACY -> SettingsGlyph.SHIELD; else -> SettingsGlyph.SLIDERS },
            onClick = page?.let { target -> ({ if (!closed) open(target) }) }).also(group::addRow)
    private fun reload() {
        if (closed) return
        val token = ++epoch
        rows.removeAllViews()
        val runtime = group(t("应用与运行状态", "App and runtime"))
        val connection = row(runtime, t("数据服务", "Data service"), t("正在检查", "Checking"))
        row(runtime, t("应用版本", "App version"), BuildConfig.VERSION_NAME.substringBefore('+'))
        val build = row(runtime, t("版本类型", "Build type"), if (BuildConfig.DEBUG)
            t("开发验收版", "Development build") else t("正在检查", "Checking"))
        row(runtime, t("录音功能", "Recording"), if (caps.voice) t("已接入", "Available") else t("此版本未开放", "Not enabled in this version"),
            t("录音需麦克风授权；本页不会启动录音。", "Microphone permission is required. This page never starts recording."), Page.INPUT)
        if ("get_host_port_status" in caps.commands) gateway.invoke(scope, "get_host_port_status", decode = {
            val reply = it as JSONObject
            check(reply.getInt("schemaVersion") == 1)
            reply.getBoolean("readyForDistribution")
        }) { result ->
            if (closed || token != epoch) return@invoke
            connection.bindValue(if (result.isSuccess) t("已连接", "Connected") else t("暂时无法连接", "Connection unavailable"))
            build.bindValue(when {
                result.getOrNull() == true -> t("已通过分发检查", "Distribution checks complete")
                BuildConfig.LOCAL_NATIVE_ACCEPTANCE -> t("本地验收版", "Local acceptance build")
                else -> t("开发版本，尚待验收", "Development build; acceptance pending")
            })
        } else connection.bindValue(t("此版本不提供检查", "Check not available in this version"))
        runtime.footer(t("已接入不代表已通过真机验证。遇到问题时，可在下方检查配置和系统权限。", "Feature availability is not device acceptance. Check configuration and system permissions below."))

        val configuration = group(t("语音配置检查", "Speech configuration"))
        val asr = row(configuration, t("语音识别", "Speech recognition"), t("正在读取", "Loading"), page = Page.CHANNELS)
        val llm = row(configuration, t("文字处理", "Text processing"), t("正在读取", "Loading"), page = Page.CHANNELS)
        val omni = row(configuration, t("音频模型", "Audio model"), t("正在读取", "Loading"), page = Page.CHANNELS)
        if ("get_credentials" in caps.commands) gateway.invoke(scope, "get_credentials", decode = NativeScreenData::credentials) { reply ->
            if (closed || token != epoch) return@invoke
            val status = reply.getOrNull()
            fun value(configured: Boolean?) = when (configured) {
                true -> t("已配置", "Configured")
                false -> t("尚未配置", "Not configured")
                null -> t("暂时无法读取", "Status unavailable")
            }
            asr.bindValue(value(status?.asrConfigured)); llm.bindValue(value(status?.llmConfigured)); omni.bindValue(value(status?.omniConfigured))
        } else listOf(asr, llm, omni).forEach { it.bindValue(t("此版本不提供检查", "Check not available in this version")) }
        configuration.footer(t("“已配置”仅表示保存了所需设置，不代表网络已连通。连接测试请进入对应渠道配置页。", "Configured means the required settings are saved, not that a connection test passed. Test connections in the provider editor."))

        val input = group(t("输入连接与数据", "Input and data"))
        overlayRow = row(input, t("悬浮球", "Floating overlay"), "", page = Page.INPUT)
        row(input, t("系统权限与输入法", "System permissions and keyboard"), t("检查与恢复", "Check and recover"), page = Page.INPUT)
        row(input, t("记录保留与隐私", "History retention and privacy"), t("管理", "Manage"), page = Page.PRIVACY)
        refreshPlatformStatus()
        input.footer(t("系统授权和恢复操作都需要你手动确认，不会在检查时自动执行。", "Permission and recovery actions require your explicit confirmation; checks never apply them automatically."))
        rows.addView(MainUiViews.action(activity, t("刷新检查", "Refresh checks"), theme, false, ::reload))
    }
    fun refreshPlatformStatus() {
        if (closed) return
        val value = when {
            !runCatching { Settings.canDrawOverlays(activity) }.getOrDefault(false) -> t("需要系统授权", "System permission required")
            OpenLessOverlayService.isOverlayVisible() -> t("已显示", "Visible")
            else -> t("未显示", "Hidden")
        }
        overlayRow?.bindValue(value)
    }
    fun close() { closed = true; scope.close() }
}
