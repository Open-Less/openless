package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.text.InputType
import android.widget.LinearLayout
import androidx.lifecycle.ViewModel
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** UI-only device flow. Never persist saved-state credentials or GitHub device codes. */
class NativeAccountFlow : ViewModel() {
    data class Ticket(val id: String, val code: String, val verify: Uri, val seconds: Long)
    var ticket: Ticket? = null
    var account: JSONObject? = null // Public display state only; never an OAuth token.
    var nextPollAt = 0L
}

internal class NativeAccountSettingsView(
    private val activity: Activity, private val gateway: NativeUiGateway,
    private val capabilities: NativeMainCapabilities, private val flow: NativeAccountFlow,
    private val theme: MainUiTheme
) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val state = MainUiViews.column(activity)
    private val actions = MainUiViews.column(activity)
    private val message = MainUiViews.text(activity, "", 14f, theme.secondaryText)
    private val copy = MainUiCopy()
    private val words = NativeSettingsCopy(copy)
    private val actionGroups = linkedMapOf<String, MainSettingsGroup>()
    private var status: JSONObject? = null
    private var account: JSONObject? = flow.account
    private var closed = false
    private var configDialog: NativeSheetDialog? = null
    val hasModal get() = configDialog?.isShowing == true
    var busy = false
        private set
    private fun t(zh: String, en: String) = copy.text(zh, en)
    companion object {
        private const val STATUS = "cloud_sync_e2ee_status"
        private const val ACCOUNT = "get_native_account_status"
    }

    init {
        orientation = VERTICAL
        addView(MainUiViews.card(activity, theme).apply {
            addView(MainUiViews.text(activity, t("OpenLess 账户", "OpenLess account"), 20f, theme.text, true))
            addView(state)
        }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        addView(actions, LayoutParams(-1, -2))
        addView(message)
        refresh()
    }
    fun close() { closed = true; scope.close(); configDialog?.dismiss(); configDialog = null }
    private fun refresh() {
        if (STATUS !in capabilities.commands) {
            message.text = t("此宿主未提供账户同步。", "Account sync is not provided by this host.")
            return
        }
        if (ACCOUNT in capabilities.commands) send(ACCOUNT) {
            account = it as JSONObject; flow.account = account
            send(STATUS) { value -> status = value as JSONObject }
        } else send(STATUS) { status = it as JSONObject }
    }
    private fun send(command: String, args: JSONObject = JSONObject(), done: (Any) -> Unit = {}) {
        if (busy || closed || command !in capabilities.commands) return
        busy = true
        message.text = t("处理中…", "Working…")
        render()
        gateway.invoke(scope, command, args, { it }) { result ->
            if (closed) return@invoke
            busy = false
            message.text = ""
            try {
                result.fold(done) { message.text = t("操作未完成，请检查状态后重试。", "Could not complete. Check the status before retrying.") }
            } catch (_: Exception) { message.text = t("无法读取返回状态。", "Could not read the returned status.") }
            render()
        }
    }
    private fun action(label: String, command: String? = null, run: () -> Unit) {
        if (command != null && command !in capabilities.commands) return
        val title = when (command) {
            "cloud_sync_e2ee_refresh_backup_metadata" -> t("云端备份状态", "Cloud backup status")
            "cloud_sync_e2ee_configure_server", "cloud_sync_e2ee_sign_in_with_token" -> t("同步连接", "Sync connection")
            "cloud_sync_e2ee_sign_out", "sign_out_native_account" -> t("账户管理", "Account management")
            else -> t("账户与授权", "Account and authorization")
        }
        val group = actionGroups.getOrPut(title) { MainSettingsGroup(activity, title, theme).also {
            actions.addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
        } }
        group.addRow(MainSettingsRow(activity, label, theme = theme,
            glyph = if (command in setOf("cloud_sync_e2ee_sign_out", "sign_out_native_account")) SettingsGlyph.SHIELD else SettingsGlyph.PERSON, onClick = {
            if (!closed && !busy) run()
        }).apply { isEnabled = !busy; alpha = if (busy) 0.45f else 1f })
    }
    private fun render() {
        state.removeAllViews(); actions.removeAllViews(); actionGroups.clear()
        val s = status
        val auth = s?.optString("authState")
        val githubSignedIn = account?.optBoolean("signedIn") == true
        val custom = s != null && s.optString("serviceOrigin") != "https://apic.openless.top:9443"
        val authLabel = when {
            githubSignedIn -> account?.optString("login").orEmpty().ifBlank { t("GitHub 已登录", "Signed in to GitHub") }
            account != null -> t("GitHub 未登录", "Signed out of GitHub")
            busy -> t("正在读取账户", "Loading account")
            else -> t("GitHub 账户状态暂不可用，请刷新", "GitHub account status unavailable; refresh to retry")
        }
        state.addView(MainUiViews.text(activity, authLabel, 17f, theme.text))
        if (s != null) {
            if (custom) state.addView(MainUiViews.text(activity, if (auth == "signed_in")
                t("自建同步服务已连接", "Connected to custom sync server") else t("自建同步服务未连接", "Custom sync server disconnected"), 14f, theme.secondaryText))
            val sync = s.optString("syncState")
            val syncLabel = when (sync) {
                "disabled" -> t("未启用", "Disabled")
                "sign_in_required" -> t("需要登录", "Sign-in required")
                "unlock_required" -> t("需要解锁", "Unlock required")
                "ready" -> t("就绪", "Ready")
                "pending" -> t("等待同步", "Pending")
                "syncing" -> t("正在同步", "Syncing")
                "conflict" -> t("需要处理冲突", "Conflict requires review")
                "recovery_required" -> t("需要恢复", "Recovery required")
                "failed", "outcome_unknown" -> t("需要检查同步状态", "Check sync status")
                else -> t("未知", "Unknown")
            }
            state.addView(MainUiViews.text(activity, t("加密云同步：$syncLabel", "Encrypted sync: $syncLabel"), 14f, theme.secondaryText))
            if (!s.isNull("lastSuccessfulSyncAt")) {
                val time = NativeHistoryFormatting().date(s.optString("lastSuccessfulSyncAt"))
                if (time != null) state.addView(MainUiViews.text(activity,
                    t("上次成功同步：", "Last successful sync: ") + time, 14f, theme.secondaryText))
            }
            if (s.optString("serviceOrigin").isNotBlank()) state.addView(MainUiViews.text(activity,
                words.server(s.optString("serviceOrigin")), 13f, theme.secondaryText))
        }
        action(t("刷新账户状态", "Refresh account status"), if (ACCOUNT in capabilities.commands) ACCOUNT else STATUS, ::refresh)
        val ticket = flow.ticket
        if (ticket != null) {
            state.addView(MainUiViews.text(activity, ticket.code, 24f, theme.text, true).apply { setTextIsSelectable(true) })
            action(t("复制授权码", "Copy authorization code")) {
                (activity.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager)
                    .setPrimaryClip(android.content.ClipData.newPlainText("GitHub", ticket.code))
                NativeToast.show(activity, t("已复制授权码", "Authorization code copied"), theme)
            }
            action(t("打开 GitHub 授权", "Open GitHub authorization")) {
                runCatching { activity.startActivity(Intent(Intent.ACTION_VIEW, ticket.verify)) }
                    .onFailure { message.text = t("无法打开浏览器。", "Could not open the browser.") }
            }
            action(t("已授权，检查结果", "Check authorization"), "cloud_sync_e2ee_poll_sign_in") {
                if (SystemClock.elapsedRealtime() < flow.nextPollAt) {
                    message.text = t("请等待 GitHub 的轮询间隔。", "Wait for the GitHub polling interval.")
                } else {
                    flow.nextPollAt = SystemClock.elapsedRealtime() + ticket.seconds * 1000L
                    send("cloud_sync_e2ee_poll_sign_in", JSONObject().put("authorizationSessionId", ticket.id)) { value ->
                        val reply = value as JSONObject
                        when (reply.getString("status")) {
                            "signed_in" -> {
                                val user = reply.getJSONObject("account")
                                check(user.getString("githubId").isNotBlank())
                                account = JSONObject().put("signedIn", true).put("login", user.getString("login"))
                                flow.account = account; flow.ticket = null
                                refresh()
                            }
                            "pending" -> {
                                if (reply.optBoolean("slowDown")) {
                                    flow.ticket = ticket.copy(seconds = (ticket.seconds + 5).coerceAtMost(300))
                                    flow.nextPollAt = SystemClock.elapsedRealtime() + flow.ticket!!.seconds * 1000L
                                }
                                message.text = t("仍在等待 GitHub 授权。", "Waiting for GitHub authorization.")
                            }
                            else -> { flow.ticket = null; message.text = t("授权已过期或被拒绝。", "Authorization expired or was denied.") }
                        }
                    }
                }
            }
            action(t("取消授权", "Cancel authorization"), "cloud_sync_e2ee_cancel_sign_in") {
                send("cloud_sync_e2ee_cancel_sign_in", JSONObject().put("authorizationSessionId", ticket.id)) { flow.ticket = null }
            }
        } else if (!githubSignedIn && !custom && account != null) {
            action(t("使用 GitHub 登录", "Sign in with GitHub"), "cloud_sync_e2ee_begin_sign_in") {
                send("cloud_sync_e2ee_begin_sign_in") { reply ->
                    val o = reply as JSONObject
                    val url = Uri.parse(o.getString("verificationUri"))
                    check(url.scheme == "https" && url.host == "github.com" && url.userInfo == null)
                    flow.ticket = NativeAccountFlow.Ticket(o.getString("authorizationSessionId"), o.getString("userCode"),
                        url, o.getLong("intervalSeconds").coerceIn(1, 300))
                    flow.nextPollAt = SystemClock.elapsedRealtime() + flow.ticket!!.seconds * 1000L
                }
            }
        }
        if (s != null && auth == "signed_in" && s.optBoolean("canCheckBackupMetadata", false)) {
            action(t("检查云端备份状态", "Check cloud backup status"), "cloud_sync_e2ee_refresh_backup_metadata") {
                send("cloud_sync_e2ee_refresh_backup_metadata") { status = it as JSONObject }
            }
        } else if (s != null) {
            actions.addView(MainUiViews.text(activity, t("备份检查暂不可用：当前连接尚未满足备份检查所需的协议授权；此版本不提供该授权流程，也不会自动启用同步。",
                "Backup checks are unavailable: this connection lacks the required protocol consent. This version does not offer that consent flow and never enables sync automatically."), 14f, theme.secondaryText))
        }
        if (githubSignedIn) {
            action(t("退出 GitHub 账户", "Sign out of GitHub"), "sign_out_native_account") {
                configDialog = NativeSheetDialog.Builder(activity, theme).setMessage(t("退出 GitHub 账户？", "Sign out of GitHub?"))
                    .setNegativeButton(t("取消", "Cancel"), null)
                    .setPositiveButton(t("退出", "Sign out")) { _, _ -> send("sign_out_native_account") {
                        account = null; flow.account = null; refresh()
                    } }.show()
            }
        }
        if (s != null && auth == "signed_in" && (custom || !githubSignedIn)) {
            action(t("断开同步连接", "Disconnect sync"), "cloud_sync_e2ee_sign_out") {
                configDialog = NativeSheetDialog.Builder(activity, theme).setMessage(t("退出当前账户？", "Sign out of this account?"))
                    .setNegativeButton(t("取消", "Cancel"), null)
                    .setPositiveButton(t("退出", "Sign out")) { _, _ -> send("cloud_sync_e2ee_sign_out") { status = it as JSONObject } }.show()
            }
        }
        if (s != null && auth != "signed_in" && ticket == null && s.optString("serviceOrigin") != "https://apic.openless.top:9443") {
            action(t("连接自建服务", "Connect to custom server"), "cloud_sync_e2ee_sign_in_with_token") {
                send("cloud_sync_e2ee_sign_in_with_token") { status = it as JSONObject }
            }
        }
        if (s != null) action(t("配置同步服务器", "Configure sync server"), "cloud_sync_e2ee_configure_server") { configureServer() }
        actions.addView(MainUiViews.text(activity, t("GitHub 登录与自建同步连接相互独立。此版本支持账户登录；备份检查仅在已有协议授权时可用，创建备份、同步写入和恢复尚不可用。",
            "GitHub sign-in and custom sync connections are separate. Backup checks require existing protocol consent; backup creation, sync writes and restore are not available."), 14f, theme.secondaryText))
    }
    private fun configureServer() {
        val form = MainUiViews.column(activity, 16)
        val origin = NativeTextField(activity, theme).apply {
            hint = t("自建服务器地址，留空恢复官方服务", "Custom HTTPS URL (blank for official)")
            val current = status?.optString("serviceOrigin").orEmpty()
            if (current.isNotEmpty() && current != "https://apic.openless.top:9443" && NativeScreenData.validProviderEndpoint(current)) setText(current)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
        }
        val token = NativeTextField(activity, theme).apply {
            hint = t("访问令牌，重新配置时需输入", "Access token (enter again to reconfigure)")
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            isSaveEnabled = false
        }
        form.addView(origin); form.addView(token)
        val dialog = NativeSheetDialog.Builder(activity, theme).setTitle(t("同步服务器", "Sync server")).setView(form)
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        configDialog = dialog
        dialog.setOnDismissListener { token.text.clear(); if (configDialog === dialog) configDialog = null }
        dialog.show()
        dialog.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val address = origin.text.toString().trim()
            val secret = token.text.toString().trim()
            if (address.isNotEmpty() && (!NativeScreenData.validProviderEndpoint(address) || !address.startsWith("https://"))) {
                origin.error = t("请输入 HTTPS 地址", "Enter an HTTPS URL"); return@setOnClickListener
            }
            if (address.isNotEmpty() && secret.isEmpty()) {
                token.error = t("请输入访问令牌", "Enter an access token"); return@setOnClickListener
            }
            dialog.dismiss()
            send("cloud_sync_e2ee_configure_server", JSONObject().put("origin", address.takeIf { it.isNotEmpty() } ?: JSONObject.NULL)
                .put("token", secret)) { status = it as JSONObject }
        }
    }
}
