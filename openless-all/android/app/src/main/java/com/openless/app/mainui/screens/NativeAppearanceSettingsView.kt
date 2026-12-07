package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.view.Gravity
import android.widget.LinearLayout
import com.openless.app.OpenLessMigrationState
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** renderNav2AppearanceSettingsBody: every control is inline; there is no theme picker dialog. */
internal class NativeAppearanceSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme, private val changed: (String) -> Unit
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private var closed = false
    var busy = false; private set
    private var snapshot: NativeSettingsSnapshot? = null
    private var uncertain = false
    private val prefs = activity.getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE)
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val status = MainUiViews.text(activity, "", 13f, theme.danger)
    private fun group(title: String) = MainSettingsGroup(activity, title, theme, plain = true).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
    }
    init {
        orientation = VERTICAL
        val modes = listOf("system", "light", "dark")
        lateinit var selector: NativeSegmentedControl
        selector = NativeSegmentedControl(activity, listOf(t("跟随系统", "System"), t("浅色", "Light"), t("深色", "Dark")), theme) { index ->
            val before = snapshot
            if (before != null && !closed && !busy && !uncertain && modes[index] != before.preferences.theme) {
                busy = true
                gateway.invoke(scope, "update_setting_fields", NativeScreenData.themePatch(before, modes[index]), NativeScreenData::settingsSnapshot) { result ->
                    if (!closed) {
                        busy = false
                        val saved = result.getOrNull()
                        if (saved != null && saved.revision > before.revision && saved.preferences.theme == modes[index]) { snapshot = saved; changed(modes[index]) }
                        else { uncertain = true; selector.setControlsEnabled(false); status.text = t("保存结果未确认，请重新进入核对，不会自动重试", "Save not confirmed. Reopen to check; no automatic retry.") }
                    }
                }
            }
        }
        selector.setControlsEnabled(false)
        group(t("外观模式", "Appearance mode")).addControl(selector)
        if ("get_settings_snapshot" in caps.commands) gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { result ->
            if (!closed) result.fold({ snapshot = it; selector.select(modes.indexOf(it.preferences.theme).coerceAtLeast(0), false); selector.setControlsEnabled("update_setting_fields" in caps.commands) }, { status.text = t("无法读取外观设置", "Could not read appearance settings") })
        }
        val colors = group(t("主题颜色", "Theme colors"))
        val swatches = listOf("OpenLess 蓝" to "#2B5EED", "天空蓝" to "#0A84FF", "青碧" to "#0EA5E9", "靛紫" to "#5856D6", "翡翠" to "#10B981")
        val selected = prefs.getString("accent", "#2B5EED")
        colors.addControl(MainUiViews.text(activity, t("强调色", "Accent color") + "          " + swatches.firstOrNull { it.second == selected }?.first.orEmpty(), 15f, theme.text, true))
        val palette = LinearLayout(activity).apply { gravity = Gravity.CENTER_VERTICAL }
        swatches.forEach { (name, hex) ->
            palette.addView(MainUiViews.action(activity, if (hex == selected) "✓" else "", theme, false) {
                if (!busy && OpenLessMigrationState.settings { prefs.edit().putString("accent", hex).apply() }) changed(snapshot?.preferences?.theme ?: "system")
            }.apply {
                contentDescription = name; setPadding(0, 0, 0, 0); setTextColor(Color.WHITE)
                minWidth = 0; minimumWidth = 0; background = ripple(Color.parseColor(hex), activity.dp(24f), null, Color.WHITE)
                if (hex == selected) { scaleX = 1.1f; scaleY = 1.1f }
            }, LayoutParams(activity.dp(36), activity.dp(36)).apply { marginEnd = if (hex == swatches.last().second) 0 else activity.dp(10) })
        }
        colors.addControl(palette)
        colors.addControl(MainUiViews.text(activity, t("浅色背景底布", "Light canvas"), 15f, theme.text, true))
        colors.addControl(NativeSegmentedControl(activity, listOf(t("天蓝渐变", "Sky gradient"), t("纯净灰白", "Plain gray")), theme) { index ->
            if (!busy && OpenLessMigrationState.settings { prefs.edit().putString("canvas", if (index == 0) "sky" else "plain").apply() }) changed(snapshot?.preferences?.theme ?: "system")
        }.apply { select(if (prefs.getString("canvas", "sky") == "plain") 1 else 0, false) })
        val languages = group(t("语言", "Language"))
        languages.addRow(MainSettingsRow(activity, t("界面语言", "Interface language"), if (java.util.Locale.getDefault().language == "zh") "简体中文" else "English", theme = theme, plain = true, onClick = {
            val locale = if (java.util.Locale.getDefault().language == "zh") "en" else "zh-CN"
            if (!busy && OpenLessMigrationState.settings { prefs.edit().putString("locale", locale).apply() }) activity.recreate()
        }))
        languages.footer(t("当前 Android 翻译资源支持简体中文与 English；未伪造日语翻译。", "Android currently supports Simplified Chinese and English; Japanese translation is not simulated."))
        addView(status)
    }
    fun close() { closed = true; scope.close() }
}
