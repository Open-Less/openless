package com.openless.app.mainui.screens

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.widget.LinearLayout
import com.openless.app.OpenLessAccessibilityService
import com.openless.app.OpenLessKeyboardSettingsActivity
import com.openless.app.mainui.components.*

/** Android-only settings. Rendering and refresh read status, never grant permission or start a service. */
internal class NativeInputSettingsView(private val activity: Activity, private val theme: MainUiTheme,
    private val onShizuku: () -> Unit
) : LinearLayout(activity) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val bindings = linkedMapOf<MainSettingsRow, () -> String>()
    private var closed = false
    val overlay = MainSettingsGroup(activity, t("悬浮球", "Floating overlay"), theme)
    private fun group(zh: String, en: String) = MainSettingsGroup(activity, t(zh, en), theme).also(::addGroup)
    private fun addGroup(group: MainSettingsGroup) {
        addView(group, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
    }
    private fun row(group: MainSettingsGroup, title: String, subtitle: String = "", glyph: SettingsGlyph,
                    value: (() -> String)? = null, action: () -> Unit) {
        val row = MainSettingsRow(activity, title, subtitle = subtitle, theme = theme, glyph = glyph,
            onClick = { if (!closed) action() })
        group.addRow(row)
        if (value != null) bindings[row] = value
    }
    private fun launch(intent: Intent) {
        runCatching { activity.startActivity(intent) }.onFailure {
            NativeToast.show(activity, t("无法打开系统设置，请在系统设置中手动检查。", "Could not open system settings. Check them manually."), theme)
        }
    }
    init {
        orientation = VERTICAL
        val keyboard = group("键盘与打字", "Keyboard and typing")
        row(keyboard, t("键盘布局与反馈", "Keyboard layout and feedback"),
            t("高度、按键震动、拼音与学习词库", "Height, haptics, Pinyin and learned dictionaries"), SettingsGlyph.KEYBOARD) {
            launch(Intent(activity, OpenLessKeyboardSettingsActivity::class.java))
        }
        row(keyboard, t("输入法状态", "IME status"), glyph = SettingsGlyph.KEYBOARD, value = {
            val token = "${activity.packageName}/"
            val enabled = Settings.Secure.getString(activity.contentResolver, Settings.Secure.ENABLED_INPUT_METHODS).orEmpty()
                .split(':').any { it.startsWith(token) }
            val selected = Settings.Secure.getString(activity.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD).orEmpty().startsWith(token)
            listOf(if (enabled) t("已启用", "Enabled") else t("未启用", "Not enabled"),
                if (selected) t("当前默认", "Default") else t("非默认", "Not default")).joinToString(" · ")
        }) { launch(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
        row(keyboard, t("切换至 OpenLess 键盘", "Switch to OpenLess keyboard"), glyph = SettingsGlyph.KEYBOARD) {
            runCatching { (activity.getSystemService(Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager).showInputMethodPicker() }
                .onFailure { NativeToast.show(activity, t("无法打开输入法选择器", "Could not open keyboard picker"), theme) }
        }
        keyboard.footer(t("先在系统设置启用 OpenLess，再使用系统选择器切换。键盘配置在专用页面中即时生效。",
            "Enable OpenLess in system settings, then select it with the system picker. Keyboard preferences take effect in the dedicated settings page."))
        addGroup(overlay)
        val permissions = group("系统权限与后台运行", "System permissions and background")
        row(permissions, t("悬浮窗权限", "Overlay permission"), glyph = SettingsGlyph.SLIDERS, value = {
            if (Settings.canDrawOverlays(activity)) t("已允许", "Allowed") else t("未允许", "Not allowed")
        }) { launch(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${activity.packageName}"))) }
        row(permissions, t("无障碍服务", "Accessibility service"),
            t("用于将语音结果输入其他应用", "Used to enter speech results in other apps"), SettingsGlyph.SHIELD, value = {
                val manager = activity.getSystemService(Context.ACCESSIBILITY_SERVICE) as android.view.accessibility.AccessibilityManager
                val enabled = manager.getEnabledAccessibilityServiceList(android.accessibilityservice.AccessibilityServiceInfo.FEEDBACK_ALL_MASK)
                    .any { it.resolveInfo?.serviceInfo?.let { s -> s.packageName == activity.packageName && s.name == OpenLessAccessibilityService::class.java.name } == true }
                if (enabled) t("已启用", "Enabled") else t("未启用", "Not enabled")
        }) { launch(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
        row(permissions, t("麦克风权限", "Microphone permission"), glyph = SettingsGlyph.WAVE, value = {
            if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) t("已允许", "Allowed") else t("未允许", "Not allowed")
        }) { launch(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${activity.packageName}"))) }
        row(permissions, t("后台电池限制", "Background battery restriction"), glyph = SettingsGlyph.LEAF, value = {
            val manager = activity.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
            if (manager.isIgnoringBatteryOptimizations(activity.packageName)) t("已豁免", "Exempt") else t("受限制", "Restricted")
        }) {
            val manager = activity.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
            launch(if (manager.isIgnoringBatteryOptimizations(activity.packageName)) Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
                else Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${activity.packageName}")))
        }
        row(permissions, t("通知权限", "Notification permission"), glyph = SettingsGlyph.INFO, value = {
            if ((activity.getSystemService(Context.NOTIFICATION_SERVICE) as android.app.NotificationManager).areNotificationsEnabled()) t("已允许", "Allowed") else t("未允许", "Not allowed")
        }) { launch(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)) }
        permissions.footer(t("权限只能由你在系统界面确认。返回此页后会刷新状态，不会自动启动录音或授予权限。",
            "Confirm permissions in Android settings. Status refreshes on return; this page never starts recording or grants permission automatically."))
        row(group("Shizuku", "Shizuku"), t("Shizuku 状态与恢复", "Shizuku status and recovery"),
            t("检查服务、请求授权与无障碍恢复", "Service checks, permission and accessibility recovery"), SettingsGlyph.SLIDERS, action = onShizuku)
        refreshPlatformStatus()
    }
    fun refreshPlatformStatus() {
        if (closed) return
        bindings.forEach { (row, read) -> row.bindValue(runCatching(read).getOrElse { t("无法读取", "Unavailable") }) }
    }
    fun close() { closed = true; bindings.clear() }
}
