package com.openless.app.mainui.screens

import android.app.Activity
import android.widget.LinearLayout
import com.openless.app.OpenLessShizukuBridge
import com.openless.app.mainui.components.*
import org.json.JSONObject

/** Explicit Android diagnostic actions; initial status reads never authorize or recover services. */
internal class NativeShizukuSettingsView(private val activity: Activity, private val theme: MainUiTheme) : LinearLayout(activity) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var closed = false
    private var sheet: NativeSheetDialog? = null
    private var announce = false
    var busy = false
        private set
    val hasModal get() = sheet?.isShowing == true
    private val statusRow = MainSettingsRow(activity, t("服务状态", "Service status"),
        t("正在检查…", "Checking…"), theme = theme, glyph = SettingsGlyph.SLIDERS)
    private val diagnostics = NativeShizukuDiagnostics(activity) { reply ->
        if (!closed) {
            val text = reply.getOrNull()?.let { NativeSettingsCopy(copy).shizuku(it.state, it.operational) }
                ?: t("无法读取 Shizuku 状态，请重试", "Could not read Shizuku status; retry")
            statusRow.bindValue(text)
            if (announce) NativeToast.show(activity, text, theme)
            announce = false
        }
    }
    init {
        orientation = VERTICAL
        val status = group(t("服务与授权", "Service and permission"))
        status.addRow(statusRow)
        row(status, t("检查状态", "Check status")) { announce = true; refreshPlatformStatus() }
        row(status, t("请求 Shizuku 权限", "Request Shizuku permission")) {
            val accepted = runCatching { OpenLessShizukuBridge.requestPermission(activity) }.getOrDefault(false)
            NativeToast.show(activity, if (accepted) t("请在 Shizuku 界面确认授权", "Confirm permission in Shizuku")
                else t("请求未被接受，请检查管理器与服务状态", "Request not accepted. Check the manager and service."), theme)
            refreshPlatformStatus()
        }
        row(status, t("打开 Shizuku 管理器", "Open Shizuku manager")) {
            if (!runCatching { OpenLessShizukuBridge.openShizukuApp(activity) }.getOrDefault(false))
                NativeToast.show(activity, t("无法打开 Shizuku 管理器", "Could not open Shizuku manager"), theme)
        }
        status.footer(t("Shizuku 为可选能力。检查状态不会请求授权，也不会更改无障碍服务。",
            "Shizuku is optional. Status checks never request permission or modify accessibility services."))
        val recovery = group(t("无障碍恢复", "Accessibility recovery"))
        row(recovery, t("恢复无障碍服务", "Recover accessibility service")) { confirmRecovery() }
        recovery.footer(t("仅在你确认后尝试恢复；若恢复失败，请在系统无障碍设置中手动检查。",
            "Recovery runs only after confirmation. If it fails, review accessibility in Android settings."))
        refreshPlatformStatus()
    }
    private fun group(title: String) = MainSettingsGroup(activity, title, theme).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
    }
    private fun row(group: MainSettingsGroup, title: String, action: () -> Unit) {
        group.addRow(MainSettingsRow(activity, title, theme = theme, glyph = SettingsGlyph.SLIDERS,
            onClick = { if (!closed && !busy && !hasModal) action() }))
    }
    private fun confirmRecovery() {
        val message = MainUiViews.text(activity, "", 14f, theme.secondaryText)
        val owner = NativeSheetDialog.Builder(activity, theme).setTitle(t("恢复无障碍服务？", "Recover accessibility service?"))
            .setMessage(t("使用已有 Shizuku 授权检查并恢复服务，不会自动授予权限。",
                "Use existing Shizuku authorization to check and recover the service. No permission is granted automatically."))
            .setView(message).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("恢复", "Recover"), null).create()
        sheet = owner
        owner.setOnDismissListener { if (sheet === owner) sheet = null }
        owner.show()
        owner.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            if (closed || busy) return@setOnClickListener
            busy = true
            owner.setCancelable(false); owner.setCanceledOnTouchOutside(false)
            owner.getButton(android.content.DialogInterface.BUTTON_POSITIVE).isEnabled = false
            owner.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).isEnabled = false
            message.text = t("正在检查并恢复…", "Checking and recovering…")
            val context = activity.applicationContext
            Thread({
                val success = runCatching { JSONObject(OpenLessShizukuBridge.recoverAccessibilityJson(context, true)).optString("outcome") == "Success" }.getOrDefault(false)
                activity.runOnUiThread {
                    if (closed) return@runOnUiThread
                    busy = false
                    owner.setCancelable(true); owner.setCanceledOnTouchOutside(true)
                    owner.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).apply { isEnabled = true; text = t("关闭", "Close") }
                    message.text = if (success) t("恢复流程完成，请检查当前连接状态。", "Recovery completed. Check the connection state.")
                        else t("恢复未完成或无法确认，请在系统设置中检查服务。", "Recovery not confirmed. Check the service in Android settings.")
                    refreshPlatformStatus()
                }
            }, "NativeShizukuRecovery").apply { isDaemon = true }.start()
        }
    }
    fun refreshPlatformStatus() { if (!closed) diagnostics.refresh() }
    fun close() { closed = true; diagnostics.close(); sheet?.dismiss(); sheet = null }
}
