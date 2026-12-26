package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.text.InputType
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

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
    private val actionGroups = linkedMapOf<String, MainSettingsGroup>()
    private var status: JSONObject? = null
    private var account: JSONObject? = flow.account
    private var closed = false
    private var configDialog: NativeSheetDialog? = null
    private var flowObserver: AutoCloseable? = null
    private var countdown: android.widget.TextView? = null
    private val countdownTick = object : Runnable { override fun run() { if (!closed && isAttachedToWindow) { updateCountdown(); handler.postDelayed(this, 1000) } } }
    private val handler = android.os.Handler(android.os.Looper.getMainLooper())
    private val pollStatus = object : Runnable {
        override fun run() {
            if (closed || !isAttachedToWindow) return
            if (!busy && !hasModal && STATUS in capabilities.commands) {
                gateway.invoke(scope, STATUS, decode = { it as JSONObject }) { result ->
                    if (!closed) result.onSuccess { val changed = status?.toString() != it.toString(); status = it; if (changed) render() }
                }
            }
            handler.postDelayed(this, 5000)
        }
    }
    override fun onAttachedToWindow() { super.onAttachedToWindow(); handler.postDelayed(pollStatus, 5000); handler.post(countdownTick) }
    override fun onDetachedFromWindow() { handler.removeCallbacks(pollStatus); handler.removeCallbacks(countdownTick); super.onDetachedFromWindow() }
    val hasModal get() = configDialog?.isShowing == true
    var busy = false
        private set
    private fun t(zh: String, en: String) = copy.text(zh, en)
    companion object {
        private const val STATUS = "cloud_sync_e2ee_status"
        private const val ACCOUNT = "get_native_account_status"
        private const val CONSENT = "encrypted-full-snapshot-v2"
    }

    init {
        orientation = VERTICAL
        flow.configure(gateway, capabilities.commands)
        flowObserver = flow.observe {
            if (!closed) {
                val newlySignedIn = flow.account?.optBoolean("signedIn") == true && account?.optBoolean("signedIn") != true
                flow.account?.let { account = it }
                render()
                if (newlySignedIn && !busy) refresh()
                if (flow.consumeBrowserLaunch()) launchAuthorization(copyCode = true)
            }
        }
        addView(MainUiViews.card(activity, theme).apply {
            addView(state)
            background = android.graphics.drawable.GradientDrawable(android.graphics.drawable.GradientDrawable.Orientation.TL_BR, intArrayOf(theme.accentSoft, theme.surface)).apply { cornerRadius = activity.dp(20f).toFloat() }
            setPadding(activity.dp(16), activity.dp(24), activity.dp(16), activity.dp(24))
        }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        addView(message, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(8) })
        addView(actions, LayoutParams(-1, -2))
        refresh()
        if (flow.consumeBrowserLaunch()) launchAuthorization(copyCode = true)
    }
    fun close() { closed = true; handler.removeCallbacks(countdownTick); flowObserver?.close(); flowObserver = null; handler.removeCallbacks(pollStatus); scope.close(); configDialog?.dismiss(); configDialog = null }
    fun refresh() {
        if (STATUS !in capabilities.commands) {
            message.text = t("此宿主未提供账户同步。", "Account sync is not provided by this host.")
            return
        }
        val revision = flow.accountRevision
        if (ACCOUNT in capabilities.commands) send(ACCOUNT) {
            if (revision == flow.accountRevision) { account = it as JSONObject; flow.account = account }
            else account = flow.account
            send(STATUS) { value -> status = value as JSONObject }
        } else send(STATUS) { status = it as JSONObject }
    }
    private fun send(command: String, args: JSONObject = JSONObject(), done: (Any) -> Unit = {}) {
        if (busy || closed) return
        if (command !in capabilities.commands) {
            message.text = t("当前版本暂不支持", "Not available in this version")
            render()
            return
        }
        busy = true
        message.text = t("处理中…", "Working…")
        render()
        gateway.invoke(scope, command, args, { it }) { result ->
            if (closed) return@invoke
            busy = false
            message.text = ""
            try {
                result.fold(done) {
                    message.text = if (command == "cloud_sync_e2ee_apply_restore") restoreFailure(it) else
                        t("操作未完成，请检查网络、密码及同步状态后重试。", "Could not complete. Check network, password and sync status before retrying.")
                    // A failed/unknown write may have reached the server. Read status, never replay it.
                    if (command != STATUS && command != ACCOUNT) {
                        val failure = message.text
                        send(STATUS) { value -> status = value as JSONObject; message.text = failure }
                    }
                }
            } catch (_: Exception) { message.text = t("无法读取返回状态。", "Could not read the returned status.") }
            render()
        }
    }
    private fun restoreFailure(error: Throwable): String {
        val code = listOf("sync_restore_rolled_back", "recovery_required", "stale_preview", "sync_documents_source_changed", "runtime_busy", "sync_conflict_choice_required", "sync_documents_unsupported")
            .firstOrNull { Regex("(?<![a-z_])$it(?![a-z_])").containsMatchIn(error.message.orEmpty()) } ?: "unclassified"
        android.util.Log.w("OpenLessSyncRestore", "stage=ui_apply_restore outcome=failed reason=$code")
        return when (code) {
            "sync_restore_rolled_back" -> t("合并写入校验失败，已回滚本机更改。请重新预览后重试；未自动重放。", "Merge verification failed; local changes were rolled back. Preview again before retrying; nothing was replayed automatically.")
            "recovery_required" -> t("合并需要安全恢复，已暂停写入。请保留本机数据并刷新状态。", "Merge needs safe recovery; writes are paused. Keep local data and refresh status.")
            "stale_preview", "sync_documents_source_changed", "runtime_busy" -> t("合并预览已过期或本机正在使用。请重新打开预览，核对选择后再合并。", "The merge preview expired or this device is busy. Reopen the preview and review choices before merging.")
            "sync_documents_unsupported" -> t("同步快照包含本机暂无法无损恢复的字段，写入未完成。请保留数据并提供 OpenLessSyncRestore 日志。", "The snapshot contains fields this device cannot restore losslessly. Restore did not complete. Keep your data and provide OpenLessSyncRestore logs.")
            "sync_conflict_choice_required" -> t("请为所有冲突项选择保留版本后再合并。", "Choose a version for every conflict before merging.")
            else -> t("合并未完成。请刷新状态并重新预览；不会自动重复提交。", "Merge did not complete. Refresh status and preview again; it will not be resubmitted automatically.")
        }
    }
    private fun action(label: String, command: String? = null, run: () -> Unit) {
        if (command != null && command !in capabilities.commands) return
        val title = when (command) {
            "cloud_sync_e2ee_refresh_backup_metadata" -> t("云端备份状态", "Cloud backup status")
            "cloud_sync_e2ee_configure_server", "cloud_sync_e2ee_sign_in_with_token" -> t("同步连接", "Sync connection")
            "cloud_sync_e2ee_sign_out", "sign_out_native_account" -> ""
            else -> "GitHub"
        }
        val group = actionGroups.getOrPut(title) { MainSettingsGroup(activity, title, theme).also {
            actions.addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
        } }
        val danger = command in setOf("cloud_sync_e2ee_sign_out", "sign_out_native_account")
        group.addRow(MainSettingsRow(activity, label, theme = if (danger) theme.copy(text = theme.danger) else theme,
            plain = danger, disclosure = !danger,
            glyph = if (danger) null else SettingsGlyph.PERSON, onClick = {
            if (!closed && !busy) run()
        }).apply { isEnabled = !busy; alpha = if (busy) 0.45f else 1f })
    }
    private fun render() {
        message.visibility = if (message.text.isBlank()) GONE else VISIBLE
        countdown = null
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
        val avatar = android.widget.FrameLayout(activity).apply {
            background = rounded(if (githubSignedIn) theme.accent else theme.canvas, activity.dp(42f))
            if (githubSignedIn) addView(MainUiViews.text(activity, authLabel.take(1).uppercase(), 30f, android.graphics.Color.WHITE, true).apply { gravity = android.view.Gravity.CENTER }, android.widget.FrameLayout.LayoutParams(-1, -1))
            else addView(android.widget.ImageView(activity).apply { setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.PERSON, theme.secondaryText)) }, android.widget.FrameLayout.LayoutParams(activity.dp(42), activity.dp(42), android.view.Gravity.CENTER))
        }
        state.addView(avatar, LayoutParams(activity.dp(84), activity.dp(84)).apply { gravity = android.view.Gravity.CENTER_HORIZONTAL; bottomMargin = activity.dp(12) })
        state.addView(MainUiViews.text(activity, if (githubSignedIn) authLabel else t("欢迎使用 OpenLess", "Welcome to OpenLess"), 22f, theme.text, true).apply { gravity = android.view.Gravity.CENTER })
        state.addView(MainUiViews.text(activity, if (githubSignedIn) t("GitHub 已验证 · 重启保持登录", "GitHub verified · Sign-in retained") else t("登录 GitHub 开启跨设备云同步", "Sign in with GitHub for cross-device sync"), 15f, theme.secondaryText).apply { gravity = android.view.Gravity.CENTER })
        if (s != null) {
            if (custom) state.addView(MainUiViews.text(activity, if (auth == "signed_in")
                t("自建同步服务已连接", "Connected to custom sync server") else t("自建同步服务未连接", "Custom sync server disconnected"), 14f, theme.secondaryText))
        }
        val github = MainSettingsGroup(activity, "GitHub", theme)
        github.addRow(MainSettingsRow(activity, if (githubSignedIn) t("已登录 · $authLabel", "Signed in · $authLabel") else authLabel, if (githubSignedIn) t("已验证", "Verified") else "", theme = theme, glyph = SettingsGlyph.PERSON, glyphColor = if (githubSignedIn) 0xff34c759.toInt() else theme.secondaryText, disclosure = false))
        actions.addView(github, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        actionGroups["GitHub"] = github
        val ticket = flow.ticket
        if (ticket != null) {
            val box = MainUiViews.column(activity, 16).apply { background = rounded(theme.canvas, activity.dp(12f)) }
            val codeLine = LinearLayout(activity).apply { orientation = HORIZONTAL; gravity = android.view.Gravity.CENTER_VERTICAL }
            codeLine.addView(MainUiViews.text(activity, ticket.code, 20f, theme.text, true).apply {
                typeface = android.graphics.Typeface.MONOSPACE; letterSpacing = 0.06f; setTextIsSelectable(true)
            }, LayoutParams(0, -2, 1f))
            codeLine.addView(NativeGlyphButton(activity, SettingsGlyph.COPY, t("复制授权码", "Copy authorization code"), theme, theme.accent) { copyAuthorizationCode() }.apply {
                background = null
            }, LayoutParams(activity.dp(44), activity.dp(44)))
            box.addView(codeLine)
            countdown = MainUiViews.text(activity, "", 12f, theme.secondaryText).also { box.addView(it) }
            updateCountdown()
            val links = LinearLayout(activity).apply { orientation = HORIZONTAL }
            links.addView(MainUiViews.action(activity, t("重新打开浏览器", "Reopen browser"), theme, false) { launchAuthorization(false) }.apply {
                background = null; textSize = 14f; setPadding(0, 0, 0, 0)
            }, LayoutParams(0, activity.dp(44), 1f))
            links.addView(MainUiViews.action(activity, t("取消登录", "Cancel sign-in"), theme, false) { flow.cancel() }.apply {
                background = null; textSize = 14f; setTextColor(theme.secondaryText); setPadding(0, 0, 0, 0)
            }, LayoutParams(0, activity.dp(44), 1f))
            box.addView(links); github.addControl(box)
        } else if (!githubSignedIn) {
            github.addRow(MainSettingsRow(activity, t("使用 GitHub 登录", "Sign in with GitHub"), theme = theme.copy(text = theme.accent), plain = true, disclosure = false,
                onClick = { if (!flow.busy) flow.start() }).apply { isEnabled = !flow.busy; alpha = if (flow.busy) 0.45f else 1f })
        }
        val loginNotice = loginNotice()
        if (loginNotice.isNotBlank()) github.addControl(LinearLayout(activity).apply {
            orientation = HORIZONTAL; gravity = android.view.Gravity.CENTER_VERTICAL; setPadding(activity.dp(16), activity.dp(8), activity.dp(16), activity.dp(8))
            if (flow.busy) addView(android.widget.ProgressBar(activity, null, android.R.attr.progressBarStyleSmall), LayoutParams(activity.dp(20), activity.dp(20)).apply { marginEnd = activity.dp(8) })
            addView(MainUiViews.text(activity, loginNotice, 13f, if (flow.notice.contains("failed") || flow.notice.startsWith("network")) theme.danger else theme.secondaryText), LayoutParams(0, -2, 1f))
        })
        if (githubSignedIn || auth == "signed_in") syncControls(s)
        if (githubSignedIn) {
            action(t("退出账户", "Sign out"), "sign_out_native_account") {
                configDialog = NativeSheetDialog.Builder(activity, theme).asActionSheet().setTitle(t("退出 GitHub 账户？", "Sign out of GitHub?"))
                    .setMessage(t("退出后将停止跨设备云同步，可随时重新登录。", "Signing out stops cross-device sync. You can sign in again anytime."))
                    .setNegativeButton(t("取消", "Cancel"), null)
                    .setPositiveButton(t("退出账户", "Sign out")) { _, _ -> send("sign_out_native_account") {
                        account = null; flow.account = null; refresh()
                    } }.show()
            }
        }
        if (s != null && auth == "signed_in" && (custom || !githubSignedIn)) {
            action(t("断开同步连接", "Disconnect sync"), "cloud_sync_e2ee_sign_out") {
                configDialog = NativeSheetDialog.Builder(activity, theme).asActionSheet().setTitle(t("断开同步连接？", "Disconnect sync?"))
                    .setNegativeButton(t("取消", "Cancel"), null)
                    .setPositiveButton(t("退出", "Sign out")) { _, _ -> send("cloud_sync_e2ee_sign_out") { status = it as JSONObject } }.show()
            }
        }
        if (s != null && auth != "signed_in" && ticket == null && s.optString("serviceOrigin") != "https://apic.openless.top:9443") {
            action(t("连接自建服务", "Connect to custom server"), "cloud_sync_e2ee_sign_in_with_token") {
                send("cloud_sync_e2ee_sign_in_with_token") { status = it as JSONObject }
            }
        }
        if (s != null && !githubSignedIn && auth != "signed_in") action(t("同步服务器", "Sync server"), "cloud_sync_e2ee_configure_server") { configureServer() }
    }
    private fun copyAuthorizationCode() {
        val ticket = flow.ticket ?: return
        runCatching {
            (activity.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager)
                .setPrimaryClip(android.content.ClipData.newPlainText("GitHub", ticket.code))
        }.onFailure { flow.clipboardFailed() }
    }
    private fun launchAuthorization(copyCode: Boolean) {
        val ticket = flow.ticket ?: return
        if (closed || ticket.verify.toString() != "https://github.com/login/device") return
        if (copyCode) copyAuthorizationCode()
        runCatching { activity.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(ticket.verify.toString()))) }
            .onFailure { flow.browserFailed() }
    }
    private fun updateCountdown() {
        val ticket = flow.ticket ?: return
        val seconds = ((ticket.expiresAtMillis - System.currentTimeMillis()).coerceAtLeast(0) / 1000)
        countdown?.text = t("请在 GitHub 输入此代码 · ${seconds} 秒后过期", "Enter this code on GitHub · Expires in ${seconds}s")
    }
    private fun loginNotice(): String = when (flow.notice) {
        "starting" -> t("正在安全创建 GitHub 授权会话…", "Creating a secure GitHub authorization session…")
        "restoring" -> t("正在恢复待完成的登录…", "Restoring pending sign-in…")
        "waiting" -> t("授权码已准备好。在浏览器完成授权后，返回此处即可自动登录。", "Your code is ready. Authorize in the browser, then return to sign in automatically.")
        "polling" -> t("正在检查 GitHub 授权…", "Checking GitHub authorization…")
        "cancelling" -> t("正在取消并清理登录会话…", "Cancelling and clearing sign-in…")
        "expired" -> t("授权码已过期，请重新登录。", "Authorization expired. Start sign-in again.")
        "denied" -> t("GitHub 授权被拒绝或已取消，请重新登录。", "GitHub authorization was denied or cancelled. Start again.")
        "cancelled" -> t("已取消登录，待授权会话已清理。", "Sign-in cancelled; pending session cleared.")
        "browser_failed" -> t("无法打开浏览器。请手动访问 github.com/login/device 并输入上方授权码。", "Could not open a browser. Visit github.com/login/device manually and enter the code above.")
        "clipboard_failed" -> t("无法复制授权码，请手动输入上方代码。", "Could not copy the code. Enter the code above manually.")
        "network_timeout" -> t("连接 GitHub 超时，请检查网络后重试；授权会话仍保留。", "GitHub timed out. Check your network and retry; your session is retained.")
        "network_connect" -> t("无法建立 GitHub 安全连接，请检查网络、代理及系统时间。不会跳过 TLS 校验。", "Could not establish a secure GitHub connection. Check network, proxy and device time. TLS verification stays enabled.")
        "network_failed" -> t("GitHub 登录请求未完成，待授权会话会自动重试。也可点右上角刷新，或取消后重新登录。", "GitHub sign-in could not complete. A pending session will retry automatically. Tap Refresh, or cancel and start again.")
        "configuration_failed" -> t("GitHub 拒绝了设备登录配置，请反馈此问题；反复点击不会解决。", "GitHub rejected the device-login configuration. Please report this; repeated attempts will not fix it.")
        "cancel_failed" -> t("未能确认会话已清理，自动轮询已停止。请再次点击取消登录。", "Could not confirm session cleanup. Automatic polling stopped; tap Cancel sign-in again.")
        "storage_failed" -> t("无法安全保存登录会话；未打开浏览器，请检查本机安全存储。", "Could not securely save the session. Browser not opened; check device secure storage.")
        "invalid_response" -> t("无法读取有效的授权会话，请重新登录。", "Invalid authorization session. Start sign-in again.")
        else -> ""
    }
    private fun syncControls(s: JSONObject?) {
        val group = MainSettingsGroup(activity, t("端到端加密云同步 (E2EE)", "End-to-end encrypted cloud sync (E2EE)"), theme, plain = true)
        actions.addView(group, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        val unlocked = s?.optString("keyState") == "unlocked"
        val ready = s?.optBoolean("enabled") == true && unlocked
        val locked = s?.optString("syncState") == "unlock_required" || (s != null && !s.isNull("vaultId") && !unlocked)
        val label = when (s?.optString("syncState")) {
            "conflict" -> t("需要处理冲突", "Review conflicts")
            "recovery_required" -> t("需要恢复", "Recovery required")
            "failed", "outcome_unknown" -> t("同步失败，请刷新后重试", "Sync failed; refresh before retrying")
            "syncing" -> t("正在同步", "Syncing")
            "pending" -> t("等待同步", "Pending sync")
            else -> when { ready -> t("已解锁 · 自动同步", "Unlocked · Automatic sync"); locked -> t("已锁定（需输入密码）", "Locked (password required)"); else -> t("未开启", "Off") }
        }
        group.addRow(MainSettingsRow(activity, t("加密云同步", "Encrypted cloud sync"), label, theme = theme, plain = true, disclosure = false))
        group.addControl(NativeSwitch(activity, theme).apply {
            text = t("自动加密同步", "Automatic encrypted sync"); isChecked = s?.optBoolean("enabled") == true; isEnabled = !busy
            setOnCheckedChangeListener { _, checked ->
                if (!busy && !hasModal && checked != (s?.optBoolean("enabled") == true)) {
                    if (s?.optBoolean("enabled") == true) syncCommand("cloud_sync_e2ee_set_enabled", JSONObject().put("enabled", false))
                    else prepareEnable()
                    isChecked = s?.optBoolean("enabled") == true
                }
            }
        })
        fun row(zh: String, en: String, run: () -> Unit) = group.addRow(MainSettingsRow(activity, t(zh, en), theme = theme, plain = true, onClick = { if (!busy && !hasModal) run() }).apply { isEnabled = !busy; alpha = if (busy) 0.45f else 1f })
        if (unlocked) {
            if (!ready) row("继续开启自动同步", "Continue enabling automatic sync", ::prepareEnable)
            val lastSync = s?.optString("lastSuccessfulSyncAt")?.let { NativeHistoryFormatting().date(it) }.orEmpty()
            if (ready) group.addRow(MainSettingsRow(activity, t("立即同步", "Sync now"), lastSync, theme = theme, plain = true,
                onClick = { if (!busy && !hasModal) syncCommand("cloud_sync_e2ee_sync_now") }).apply { isEnabled = !busy; alpha = if (busy) 0.45f else 1f })
            row("恢复与冲突合并", "Restore and merge conflicts", ::restoreSheet)
            row("锁定同步密钥", "Lock sync key") { syncCommand("cloud_sync_e2ee_lock") }
            row("修改同步密码", "Change sync password") { passwordSheet("change") }
        } else row(if (locked) "输入密码解锁云同步" else "设置同步密码并开启", if (locked) "Unlock cloud sync with password" else "Set password and enable sync") { if (locked) passwordSheet("unlock") else prepareEnable() }
        group.addRow(MainSettingsRow(activity, t("同步服务器", "Sync server"), s?.optString("serviceOrigin").orEmpty().removePrefix("https://"), theme = theme, plain = true,
            onClick = { if (!busy && !hasModal) configureServer() }).apply { isEnabled = !busy; alpha = if (busy) 0.45f else 1f })
        if (s != null && !s.isNull("vaultId") && !s.isNull("remoteRevision") && s.optString("syncState") !in setOf("disabled", "sign_in_required", "")) {
            val danger = MainSettingsGroup(activity, "", theme, plain = true)
            actions.addView(danger)
            actionGroups[""] = danger
            danger.addRow(MainSettingsRow(activity, t("删除云端加密备份", "Delete encrypted cloud backup"), theme = theme.copy(text = theme.danger), plain = true, disclosure = false, onClick = {
                if (!busy && !hasModal) configDialog = NativeSheetDialog.Builder(activity, theme).asActionSheet()
                    .setTitle(t("删除云端加密备份？", "Delete encrypted cloud backup?"))
                    .setMessage(t("将清除服务器上的加密备份数据，本机数据保留。此操作不可撤销。", "Removes server backups but keeps local data. This cannot be undone."))
                    .setPositiveButton(t("删除云端备份", "Delete cloud backup")) { _, _ ->
                        syncCommand("cloud_sync_e2ee_delete_remote", JSONObject().put("expectedVaultId", s.getString("vaultId"))
                            .put("observedRevision", s.getString("remoteRevision")).put("confirmed", true))
                    }.setNegativeButton(t("取消", "Cancel"), null).show()
            }))
        }
    }
    private fun passwordSheet(mode: String) {
        val form = MainUiViews.column(activity)
        val secrets = mutableListOf<NativeTextField>()
        fun field(zh: String, en: String) {
            form.addView(MainUiViews.text(activity, t(zh, en), 12.5f, theme.secondaryText, true))
            form.addView(NativeTextField(activity, theme).apply {
                contentDescription = t(zh, en); hint = t("输入同步密码", "Enter sync password")
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                isSaveEnabled = false
                importantForAutofill = android.view.View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
                setSingleLine(true); minimumHeight = activity.dp(46)
                secrets += this
            }, LayoutParams(-1, -2).apply { topMargin = activity.dp(6); bottomMargin = activity.dp(12) })
        }
        if (mode == "change") field("当前同步密码", "Current sync password")
        field(if (mode == "unlock") "同步密码" else "新同步密码（至少 6 位）", if (mode == "unlock") "Sync password" else "New sync password (at least 6 characters)")
        if (mode != "unlock") field("确认同步密码", "Confirm sync password")
        form.addView(MainUiViews.text(activity, t("密码仅用于端到端加密，无法找回。请妥善保管；本机不保存密码。", "Your password protects end-to-end encryption and cannot be recovered. It is not stored on this device."), 12f, theme.secondaryText))
        val remember = NativeSwitch(activity, theme).apply {
            text = t("在本机记住同步密钥（允许重启后后台同步）", "Remember sync key on this device (background sync after restart)")
            isChecked = status?.optBoolean("keyRemembered") == true
        }
        form.addView(remember)
        form.addView(MainUiViews.text(activity, t("关闭时仅在本次进程中自动同步；重启后需手动解锁。密钥由 Android Keystore 保护，不保存同步密码。", "When off, automatic sync lasts only for this process; unlock again after restart. Android Keystore protects the key, not your password."), 12f, theme.secondaryText))
        val owner = NativeSheetDialog.Builder(activity, theme).asSettingsForm()
            .setTitle(when (mode) { "change" -> t("修改同步密码", "Change sync password"); "unlock" -> t("解锁端到端加密同步", "Unlock end-to-end encrypted sync"); else -> t("设置同步密码", "Set sync password") })
            .setView(form).setNegativeButton(t("关闭", "Close"), null).setPositiveButton(t("确认", "Confirm"), null).create()
        configDialog = owner
        owner.setOnDismissListener { secrets.forEach { it.text.clear() }; if (configDialog === owner) configDialog = null }
        owner.show()
        owner.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            if (busy) return@setOnClickListener
            val values = secrets.map { it.text.toString() }
            val password = values[if (mode == "change") 1 else 0]
            if (password.isEmpty() || (mode != "unlock" && password.length < 6)) {
                secrets[if (mode == "change") 1 else 0].error = t("密码至少 6 位", "Use at least 6 characters"); return@setOnClickListener
            }
            if (mode != "unlock" && password != values.last()) {
                secrets.last().error = t("两次密码不一致", "Passwords do not match"); return@setOnClickListener
            }
            val args = JSONObject().put("rememberKey", remember.isChecked)
            val command = when (mode) {
                "change" -> { args.put("currentPassword", values[0]).put("newPassword", password).put("confirmation", values.last()); "cloud_sync_e2ee_change_password" }
                "unlock" -> { args.put("password", password); "cloud_sync_e2ee_unlock" }
                else -> { args.put("password", password).put("passwordConfirmation", values.last()).put("consentVersion", CONSENT)
                    .put("observedRevision", status?.optString("remoteRevision")); "cloud_sync_e2ee_create" }
            }
            owner.dismiss(); syncCommand(command, args)
        }
    }
    private fun syncCommand(command: String, args: JSONObject = JSONObject()) {
        send(command, args) {
            status = it as JSONObject
            if (command == "cloud_sync_e2ee_unlock") {
                // Unlock may decrypt an existing vault without a local baseline.
                // Core decides whether restore review is required; never upload
                // this device's initial state over that remote snapshot.
                send("cloud_sync_e2ee_prepare_enable", JSONObject().put("consentVersion", CONSENT)) { reply -> prepared(reply as JSONObject) }
            } else refresh()
        }
    }
    private fun prepared(reply: JSONObject) {
        status = reply.getJSONObject("status")
        when (reply.getString("nextStep")) {
            "create" -> passwordSheet("setup")
            "unlock" -> passwordSheet("unlock")
            "restore_review" -> restoreSheet()
            "ready" -> syncCommand("cloud_sync_e2ee_set_enabled", JSONObject().put("enabled", true))
            else -> error("Unsupported encrypted sync preparation step")
        }
    }
    private fun prepareEnable() {
        // GitHub login can be known while the independent E2EE status read failed.
        // A visible enable action must retry that read, not silently do nothing.
        val reviewed = status ?: run {
            send(STATUS) { status = it as JSONObject; prepareEnable() }
            return
        }
        configDialog = NativeSheetDialog.Builder(activity, theme).asSettingsForm()
            .setTitle(t("开启端到端加密同步", "Enable end-to-end encrypted sync"))
            .setMessage(t("将加密同步设置、词典、风格、历史及提供商凭据到当前服务器。同步密码无法找回。更换服务器或账户后需重新确认。", "Encrypt and sync settings, dictionary, styles, history and provider credentials to this server. Your password cannot be recovered. Review again after changing server or account."))
            .setNegativeButton(t("取消", "Cancel"), null)
            .setPositiveButton(t("同意并继续", "Agree and continue")) { _, _ ->
                val scope = JSONObject().put("serviceOrigin", reviewed.getString("serviceOrigin"))
                    .put("accountId", reviewed.optJSONObject("account")?.opt("githubId") ?: JSONObject.NULL)
                    .put("vaultId", reviewed.opt("vaultId") ?: JSONObject.NULL)
                send("cloud_sync_e2ee_prepare_enable", JSONObject().put("consentVersion", CONSENT).put("expectedScope", scope)) {
                    prepared(it as JSONObject)
                }
            }.show()
    }
    private fun restoreSheet() {
        val revision = status?.optString("remoteRevision").orEmpty()
        send("cloud_sync_e2ee_preview_restore", JSONObject().put("observedRevision", revision)) {
            val preview = it as JSONObject
            val form = MainUiViews.column(activity)
            val counts = preview.getJSONObject("counts")
            val labels = mapOf("preferences" to t("应用设置", "App settings"), "ui_preferences" to t("界面设置", "Appearance settings"),
                "channels" to t("服务渠道", "Provider channels"), "provider_credentials" to t("提供商凭据", "Provider credentials"),
                "dictionary" to t("云端词典条目", "Cloud dictionary entries"), "vocabulary_presets" to t("词库预设", "Vocabulary presets"),
                "corrections" to t("纠错规则", "Correction rules"), "style_packs" to t("云端风格配置", "Cloud style settings"),
                "history" to t("历史记录", "History"), "activity" to t("使用统计", "Activity"), "device_profile" to t("设备设置", "Device settings"))
            counts.keys().forEach { key -> form.addView(MainSettingsRow(activity, labels[key] ?: key, counts.getInt(key).toString(), theme = theme, plain = true, disclosure = false)) }
            form.addView(MainUiViews.text(activity, t("冲突项：${preview.getJSONArray("conflicts").length()}", "Conflicts: ${preview.getJSONArray("conflicts").length()}"), 14f, theme.secondaryText))
            val choices = org.json.JSONArray()
            val conflicts = preview.getJSONArray("conflicts")
            for (i in 0 until conflicts.length()) {
                val conflict = conflicts.getJSONObject(i)
                val choice = JSONObject().put("id", conflict.getString("id")).put("side", "local")
                choices.put(choice)
                form.addView(NativeSwitch(activity, theme).apply {
                    text = t("${conflict.getString("kind")}：使用云端版本（关闭保留本机）", "${conflict.getString("kind")}: use cloud version (off keeps local)")
                    setOnCheckedChangeListener { _, checked -> choice.put("side", if (checked) "cloud" else "local") }
                })
            }
            form.addView(MainUiViews.text(activity, t("合并将应用以上选择；未冲突的数据由 Core 合并。设备专属设置需要复核。", "Merge applies these choices; Core merges non-conflicting data. Review device-specific settings."), 13f, theme.secondaryText))
            val review = preview.optJSONArray("deviceSettingsToReview")
            if (review != null) for (i in 0 until review.length()) form.addView(MainUiViews.text(activity,
                if (review.getString(i) == "device_profile") t("请复核本机音频、模型路径和设备专属设置", "Review local audio, model paths and device-specific settings") else review.getString(i), 13f, theme.secondaryText))
            form.addView(MainUiViews.action(activity, t("合并云端与本机数据", "Merge cloud and local data"), theme, true) {
                android.util.Log.i("OpenLessSyncRestore", "stage=ui_merge_click busy=$busy closed=$closed choices=${choices.length()}")
                if (!busy && !closed) {
                    configDialog?.dismiss()
                    syncCommand("cloud_sync_e2ee_apply_restore", JSONObject().put("previewId", preview.getString("previewId"))
                        .put("mode", "merge").put("conflictChoices", choices))
                }
            }, LayoutParams(-1, activity.dp(46)).apply { topMargin = activity.dp(16) })
            configDialog = NativeSheetDialog.Builder(activity, theme).asSettingsForm().setTitle(t("恢复与冲突合并", "Restore and merge conflicts"))
                .setView(form).setNegativeButton(t("关闭", "Close"), null).show()
        }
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
        form.addView(MainUiViews.text(activity, t("服务器地址", "Server address"), 12.5f, theme.secondaryText, true))
        origin.contentDescription = t("同步服务器地址", "Sync server URL")
        origin.hint = "https://apic.openless.top:9443"
        form.addView(origin)
        form.addView(MainUiViews.text(activity, t("自建服务访问令牌（Android 宿主要求）", "Custom-server access token (required by Android host)"), 12.5f, theme.secondaryText))
        form.addView(token)
        val dialog = NativeSheetDialog.Builder(activity, theme).asSettingsForm().setTitle(t("同步服务器", "Sync server")).setView(form)
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        configDialog = dialog
        dialog.setOnDismissListener { token.text.clear(); if (configDialog === dialog) configDialog = null }
        dialog.show()
        dialog.getButton(android.content.DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val address = origin.text.toString().trim().removeSuffix("/").let {
                if (it == "https://apic.openless.top:9443") "" else it
            }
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
