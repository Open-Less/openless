package com.openless.app.mainui.screens

import android.app.Activity
import android.widget.LinearLayout
import com.openless.app.BuildConfig
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

/** A support page with readable summaries and real destinations, never a host/API dump.
 * Reading or refreshing this page cannot change settings, request permission or start capture.
 */
internal class NativeAdvancedSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme,
    private val editRetention: (NativeSettingsSnapshot, Boolean) -> Unit = { _, _ -> }, private val open: (Page) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private var closed = false
    private var epoch = 0L
    private var snapshot: NativeSettingsSnapshot? = null
    private var busy = false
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
    private val loading get() = t("正在读取…", "Loading…")
    private val unavailable get() = t("暂时无法读取，请重新进入此页", "Unavailable; reopen this page to retry")
    private val unsupported get() = t("当前版本暂不支持", "Not available in this version")

    private fun reload() {
        if (closed) return
        val token = ++epoch
        removeAllViews()

        val privacy = group("数据与隐私", "Data and privacy")
        val canReadSettings = "get_settings_snapshot" in caps.commands
        val canEditSettings = canReadSettings && "update_setting_fields" in caps.commands
        val retention = row(privacy, t("历史记录", "History retention"), if (canReadSettings) loading else unsupported,
            glyph = SettingsGlyph.SHIELD, action = if (canEditSettings) ({ snapshot?.let { editRetention(it, false) } }) else null)
        val audio = row(privacy, t("调试录音", "Debug recordings"), if (canReadSettings) loading else unsupported,
            glyph = SettingsGlyph.SHIELD, action = if (canEditSettings) ({ snapshot?.let { editRetention(it, true) } }) else null)
        val cursor = NativeSwitch(activity, theme).apply {
            text = t("允许读取光标上下文", "Allow cursor context")
            isEnabled = false
            setPadding(activity.dp(16), activity.dp(12), activity.dp(16), activity.dp(12))
        }
        privacy.addControl(cursor)
        if (canReadSettings) gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { reply ->
            if (closed || token != epoch) return@invoke
            snapshot = reply.getOrNull()
            val prefs = snapshot?.preferences
            cursor.setOnCheckedChangeListener(null)
            cursor.isChecked = prefs?.cursorContextEnabled == true
            cursor.isEnabled = prefs != null && canEditSettings && !busy
            cursor.setOnCheckedChangeListener { _, enabled ->
                val before = snapshot
                if (before != null && !busy && !closed) {
                    busy = true; cursor.isEnabled = false
                    gateway.invoke(scope, "update_setting_fields", JSONObject().put("expectedRevision", before.revision)
                        .put("edits", JSONObject().put("/cursorContextEnabled", enabled)), NativeScreenData::settingsSnapshot) {
                        if (!closed && token == epoch) {
                            busy = false
                            val saved = it.getOrNull()
                            if (saved == null || saved.revision <= before.revision || saved.preferences.cursorContextEnabled != enabled)
                                NativeToast.show(activity, t("保存未确认，请核对状态", "Save not confirmed; check status"), theme)
                            reload()
                        }
                    }
                }
            }
            retention.bindValue(prefs?.let { words.historyCount(it.historyMaxEntries ?: 200) } ?: unavailable)
            audio.bindValue(prefs?.let { if (it.debugAudio) words.retention(it.retentionDays) else t("不保留录音", "Not retaining audio") } ?: unavailable)
        }
        privacy.footer(t("关闭光标上下文后，不读取或发送编辑器光标前后的文字。调试录音包含你的声音，仅建议在排查问题时保留。",
            "When cursor context is off, text before and after the editor cursor is not read or sent. Debug recordings contain your voice; retain them only for troubleshooting."))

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
    }
    fun refreshPlatformStatus() = Unit
    fun close() { closed = true; scope.close() }
}
