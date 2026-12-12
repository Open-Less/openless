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
    val hasModal get() = languageDialog?.isShowing == true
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
        val swatches = listOf(t("OpenLess 蓝", "OpenLess blue") to "#2B5EED", t("天空蓝", "Sky blue") to "#0A84FF", t("青碧", "Cyan") to "#0EA5E9", t("靛紫", "Indigo") to "#5856D6", t("翡翠", "Emerald") to "#10B981")
        val selected = prefs.getString("accent", "#2B5EED")
        val accentCard = MainUiViews.column(activity, 16)
        val heading = LinearLayout(activity).apply { gravity = Gravity.CENTER_VERTICAL }
        heading.addView(MainUiViews.text(activity, t("强调色", "Accent color"), 15f, theme.text, true), LayoutParams(0, -2, 1f))
        heading.addView(MainUiViews.text(activity, swatches.firstOrNull { it.second == selected }?.first ?: swatches.first().first, 13f, theme.secondaryText).apply {
            gravity = Gravity.END
        })
        accentCard.addView(heading)
        val palette = LinearLayout(activity).apply {
            tag = "appearance-accent-palette"
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, activity.dp(12), 0, 0)
            clipChildren = false
        }
        swatches.forEach { (name, hex) ->
            palette.addView(MainUiViews.action(activity, if (hex == selected) "✓" else "", theme, false) {
                if (!busy && OpenLessMigrationState.settings { prefs.edit().putString("accent", hex).apply() }) changed(snapshot?.preferences?.theme ?: "system")
            }.apply {
                contentDescription = name; setPadding(0, 0, 0, 0); setTextColor(Color.WHITE)
                minWidth = 0; minimumWidth = 0
                stateListAnimator = null; elevation = 0f
                background = NativeAccentSwatchDrawable(activity, Color.parseColor(hex), theme.surface, hex == selected)
                minimumHeight = activity.dp(48)
                isSelected = hex == selected
            }, LayoutParams(0, activity.dp(48), 1f).apply {
                marginStart = activity.dp(4); marginEnd = activity.dp(4)
            })
        }
        accentCard.addView(palette)
        colors.addControl(accentCard)
        // The wireframe has two independent cards within the Theme colors section, 8dp apart.
        val canvasCard = MainUiViews.card(activity, theme, 16)
        colors.addView(canvasCard, LayoutParams(-1, -2).apply { topMargin = activity.dp(8) })
        canvasCard.addView(MainUiViews.text(activity, t("浅色背景底布", "Light canvas"), 15f, theme.text, true), LayoutParams(-1, -2).apply { bottomMargin = activity.dp(10) })
        canvasCard.addView(NativeSegmentedControl(activity, listOf(t("天蓝渐变", "Sky gradient"), t("纯净灰白", "Plain gray")), theme) { index ->
            if (!busy && OpenLessMigrationState.settings { prefs.edit().putString("canvas", if (index == 0) "sky" else "plain").apply() }) changed(snapshot?.preferences?.theme ?: "system")
        }.apply { select(if (prefs.getString("canvas", "sky") == "plain") 1 else 0, false) })
        val languages = group(t("语言", "Language"))
        val tags = listOf("zh-CN", "en", "ja")
        val names = arrayOf("简体中文", "English", "日本語")
        val currentLanguage = java.util.Locale.getDefault().language
        val selectedLanguage = tags.indexOfFirst { java.util.Locale.forLanguageTag(it).language == currentLanguage }.let { if (it < 0) 1 else it }
        languages.addRow(MainSettingsRow(activity, t("界面语言", "Interface language"), names[selectedLanguage], theme = theme, plain = true, onClick = {
            if (!busy && !closed) {
                languageDialog?.dismiss()
                languageDialog = NativeSheetDialog.Builder(activity, theme).asSettingsPicker()
                    .setTitle(t("界面语言", "Interface language"))
                    .setSingleChoiceItems(names, selectedLanguage) { dialog, index ->
                        if (!busy && !closed && OpenLessMigrationState.settings { prefs.edit().putString("locale", tags[index]).apply() }) {
                            dialog.dismiss(); activity.recreate()
                        }
                    }.setNegativeButton(t("取消", "Cancel"), null).create().also { it.show() }
            }
        }))
        addView(status)
    }
    private var languageDialog: NativeSheetDialog? = null
    fun close() { closed = true; languageDialog?.dismiss(); languageDialog = null; scope.close() }
}
