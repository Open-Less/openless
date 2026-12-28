package com.openless.app

import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.view.View
import android.view.WindowManager
import android.widget.*
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeRuntime
import org.json.JSONArray
import org.json.JSONObject

class OpenLessCloudSyncActivity : ComponentActivity(), NativeCoreEvents.Listener {
    private val scope = NativeRuntime.openScreenScope()
    private val timer = Handler(Looper.getMainLooper())
    private lateinit var subscription: NativeCoreEvents.Subscription
    private lateinit var panel: LinearLayout
    private lateinit var status: TextView
    private lateinit var notice: TextView
    private lateinit var pairing: TextView
    private lateinit var history: CheckBox
    private lateinit var secrets: CheckBox
    private var scopesLoaded = false
    private var busy = false
    private var reauthNeeded = false
    private var flow: String? = null
    private var epoch = 0
    private var phraseDialog: AlertDialog? = null
    private var review: AlertDialog? = null
    private var recovery = ""
    private val guard = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() { notice.text = "请先抄写恢复词" }
    }

    private fun text(label: String, heading: Boolean = false) = TextView(this).apply {
        text = label
        textSize = if (heading) 20f else 15f
        setPadding(0, if (heading) 38 else 14, 0, 10)
        isSaveEnabled = false
        panel.addView(this)
    }
    private fun field(label: String, secret: Boolean = false) = EditText(this).apply {
        hint = label
        inputType = InputType.TYPE_CLASS_TEXT or if (secret) InputType.TYPE_TEXT_VARIATION_PASSWORD else InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        isSaveEnabled = false
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
        panel.addView(this)
    }
    private fun action(label: String, task: () -> Unit) {
        panel.addView(Button(this).apply { text = label; setOnClickListener { task() } })
    }
    private fun confirm(label: String, task: () -> Unit) {
        AlertDialog.Builder(this).setMessage(label).setNegativeButton("取消", null)
            .setPositiveButton("确认") { _, _ -> task() }.show()
    }
    private fun EditText.takeSecret(): String = text.toString().also { text.clear() }
    private fun EditText.optional(): Any = takeSecret().takeIf { it.isNotEmpty() } ?: JSONObject.NULL
    private fun scopes() = JSONObject().put("scopes", JSONArray().apply {
        put("Core")
        if (history.isChecked) put("History")
        if (secrets.isChecked) put("Credentials")
    })
    private fun hint(code: String?): String = when (code) {
        "busy", "runtime_busy", "stale_preview", "revision_conflict" -> "内容有变化，请重新检查后再试。"
        "wrong_passphrase", "unlock_required" -> "请核对本机口令并解锁。"
        "invalid_passphrase" -> "本机口令应为 12–512 字节。"
        "invalid_recovery_phrase" -> "请核对恢复词。"
        "sign_in_required" -> "请先用 GitHub 登录。"
        "account_changed" -> "当前 GitHub 账号与原同步库不一致，请切回原账号或先断开。"
        "dav_access_denied" -> "请检查 WebDAV 用户名、密码或令牌权限。"
        "strong_etag_required" -> "服务器需要支持强 ETag。"
        "integrity_failed", "rollback_detected", "vault_missing", "recovery_required" -> "请暂停写入，用可信设备核对资料库。"
        "secure_storage_denied", "local_storage_unavailable" -> "请检查系统密钥和本地存储。"
        "device_revoked" -> "设备已被撤销，请重新加入。"
        "recovery_without_anchor" -> "未提供回执，首次恢复无法识别服务器返回的旧版本。"
        "session_revocation_unconfirmed" -> "本机已断开，远端会话撤销尚未确认。"
        else -> "操作未完成，请检查配置和网络后重试。"
    }

    private fun runCommand(command: String, args: JSONObject = JSONObject(), done: (Any) -> Unit = {}) {
        val interrupt = command == "syncCancel" || command == "githubCancelDeviceFlow"
        if (!interrupt && busy) return
        if (!interrupt) { busy = true; notice.text = "正在处理…" }
        NativeRuntime.invoke(scope, command, args, { it }) { result ->
            if (!interrupt) busy = false
            result.onSuccess { value ->
                val warning = (value as? JSONObject)?.optString("warningCode")
                notice.text = if (warning.isNullOrBlank() || warning == "null") "已完成" else hint(warning)
                done(value)
            }.onFailure {
                if (command == "syncCreateVault") guard.isEnabled = false
                if (command == "githubPollDeviceFlow") cancelLogin()
                if (it.message == "sign_in_required") reauthNeeded = true
                notice.text = hint(it.message)
                if (command == "syncResolveConflict") conflicts()
            }
            refresh()
        }
    }

    private fun refresh() {
        NativeRuntime.invoke(scope, "syncStatus", decode = { it as JSONObject }) { result ->
            result.onSuccess { s ->
                status.text = "${s.optString("mode")} · ${s.optString("state")}\n待同步 ${s.optInt("pendingChanges")} · 冲突 ${s.optInt("conflictCount")}" +
                    if (s.isNull("errorCode")) "" else "\n" + hint(s.getString("errorCode"))
                if (!scopesLoaded) {
                    val selected = s.getJSONArray("scopes")
                    history.isChecked = (0 until selected.length()).any { selected.getString(it) == "History" }
                    secrets.isChecked = (0 until selected.length()).any { selected.getString(it) == "Credentials" }
                    scopesLoaded = true
                }
                pairing.text = if (s.isNull("vaultAddress")) "" else "库地址\n${s.getString("vaultAddress")}\n可信记录\n${s.optString("remotePin")}"
            }
        }
    }

    override fun onCoreEvent(kind: String, payloadJson: String) {
        if (kind == "backend:resync" || kind == "backend:bootstrap") refresh()
        if (kind == "backend:event") when (syncEventType(payloadJson)) {
            "sync_state_changed" -> {
                val state = runCatching { JSONObject(payloadJson).getJSONObject("kind").getJSONObject("payload").getString("state") }.getOrNull()
                if (state in listOf("Locked", "Revoked", "Unconfigured")) review?.dismiss()
                refresh()
            }
            "sync_conflicts_changed" -> { review?.dismiss(); refresh() }
        }
    }

    private fun cancelLogin() {
        epoch++
        timer.removeCallbacksAndMessages(null)
        flow?.let { runCommand("githubCancelDeviceFlow", JSONObject().put("flowId", it)) }
        flow = null
    }
    private fun startDeviceFlow(current: Int) {
        runCommand("githubStartDeviceFlow") next@{ raw ->
            val f = raw as JSONObject
            flow = f.getString("flowId")
            if (current != epoch) { cancelLogin(); return@next }
            val uri = Uri.parse(f.getString("verificationUri"))
            val code = f.getString("userCode")
            val expires = SystemClock.elapsedRealtime() + 1000L * f.getLong("expiresInSecs")
            var interval = f.getLong("intervalSecs").coerceAtLeast(1) * 1000L
            val prompt = "GitHub 验证码 $code"
            notice.text = prompt
            if (uri.scheme == "https") runCatching { startActivity(Intent(Intent.ACTION_VIEW, uri)) }
            fun poll() {
                if (current != epoch) return
                if (SystemClock.elapsedRealtime() >= expires) { cancelLogin(); notice.text = "验证码已过期"; return }
                if (busy) { timer.postDelayed({ poll() }, interval); return }
                runCommand("githubPollDeviceFlow", JSONObject().put("flowId", flow)) check@{ value ->
                    if (epoch != current) return@check
                    when ((value as JSONObject).getString("kind")) {
                        "authorized" -> { flow = null; reauthNeeded = false; notice.text = "已登录，可选择官方 WebDAV" }
                        "pending", "slowDown" -> {
                            if (value.getString("kind") == "slowDown") interval += 5000L
                            notice.text = prompt
                            timer.postDelayed({ poll() }, interval)
                        }
                        else -> { cancelLogin(); notice.text = "登录未完成" }
                    }
                }
            }
            timer.postDelayed({ poll() }, interval)
        }
    }

    private fun login() {
        cancelLogin()
        val current = epoch
        if (reauthNeeded) {
            startDeviceFlow(current)
            return
        }
        runCommand("githubAuthStatus") { auth ->
            if (current != epoch) return@runCommand
            if ((auth as JSONObject).getBoolean("signedIn")) { notice.text = "已登录，可选择官方 WebDAV"; return@runCommand }
            startDeviceFlow(current)
        }
    }

    private fun displayPhrase(created: JSONObject) {
        val phrase = created.getString("recoveryPhrase")
        created.remove("recoveryPhrase")
        val dialog = AlertDialog.Builder(this).setTitle("只显示一次，请离线抄写")
            .setMessage(phrase).setCancelable(false)
            .setPositiveButton("已抄写并核对") { dialog, _ ->
                (dialog as AlertDialog).setMessage("")
                guard.isEnabled = false
                phraseDialog = null
                refresh()
            }.create()
        phraseDialog = dialog
        dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        dialog.show()
    }

    private fun showTransfer(title: String, content: String) {
        val value = TextView(this).apply { text = content; setTextIsSelectable(true); isSaveEnabled = false }
        val dialog = AlertDialog.Builder(this).setTitle(title).setView(ScrollView(this).apply { addView(value) })
            .setPositiveButton("完成", null).create()
        dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        dialog.show()
    }

    private fun devices() = runCommand("syncListDevices") { list ->
        val rows = list as JSONArray
        val names = Array(rows.length()) { rows.getString(it) }
        AlertDialog.Builder(this).setTitle("选择设备").setItems(names) { _, index ->
            val args = JSONObject().put("deviceFingerprint", names[index])
            AlertDialog.Builder(this).setMessage(names[index]).setPositiveButton("补发回执") { _, _ ->
                runCommand("syncDeviceReceipt", args) { showTransfer("签名回执", it as String) }
            }.setNegativeButton("撤销") { _, _ ->
                confirm("撤销会轮换密钥。设备已收到的数据无法收回。") { runCommand("syncRevokeDevice", args) }
            }.show()
        }.show()
    }

    private fun conflicts() {
        runCommand("syncListConflicts") { raw ->
            val rows = raw as JSONArray
            if (rows.length() == 0) { notice.text = "没有冲突"; return@runCommand }
            val names = Array(rows.length()) { rows.getJSONObject(it).getString("conflictId") }
            review = AlertDialog.Builder(this).setTitle("逐项检查冲突").setItems(names) { _, index ->
                val item = rows.getJSONObject(index)
                val versions = item.getJSONArray("reviewedVersions")
                val labels = Array(versions.length()) { i ->
                    if (versions.isNull(i)) "删除此项" else (if (item.getString("scope") == "Credentials") "密钥指纹 " else "") + versions.getString(i)
                }
                review = AlertDialog.Builder(this).setTitle("选择保留版本").setItems(labels) { _, i ->
                    confirm("确认采用该版本？") {
                        runCommand("syncResolveConflict", JSONObject().put("conflictId", names[index])
                            .put("reviewedVersions", versions).put("choice", versions.get(i)))
                    }
                }.create().also { it.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE); it.show() }
            }.show()
        }
    }

    private fun localReport(report: JSONObject) {
        val tasks = mutableListOf<Pair<String, () -> Unit>>()
        if (report.optBoolean("canRetryRecovery")) tasks.add("重试本地恢复" to {
            runCommand("retryLocalRecovery") { localReport(it as JSONObject) }
        })
        if (report.optBoolean("canQuarantine")) tasks.add("隔离待恢复记录" to {
            confirm("确认保留并隔离待恢复记录？") {
                runCommand("quarantineLocalSyncRecovery") { localReport(it as JSONObject) }
            }
        })
        report.optJSONObject("activeQuarantine")?.let { record ->
            val args = JSONObject().put("quarantineId", record.getString("quarantineId"))
            if (record.optBoolean("canInspectJournal")) tasks.add("检查隔离记录" to {
                runCommand("inspectQuarantinedSyncRecovery", args) { showTransfer("隔离记录摘要", it.toString()) }
            })
            if (report.optBoolean("canAcceptQuarantinedLocal")) tasks.add("核准本地状态" to {
                confirm("已检查隔离记录，确认采用本地状态？") {
                    runCommand("acceptQuarantinedLocalState", args) { localReport(it as JSONObject) }
                }
            })
        }
        AlertDialog.Builder(this).setTitle("本地恢复 · " + report.optString("kind"))
            .setItems(tasks.map { it.first }.toTypedArray()) { _, index -> tasks[index].second() }
            .setNegativeButton("返回", null).show()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onBackPressedDispatcher.addCallback(this, guard)
        panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            isSaveFromParentEnabled = false
        }
        val header = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val scroll = ScrollView(this).apply { addView(panel) }
        ViewCompat.setOnApplyWindowInsetsListener(header) { v, insets ->
            val edges = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.ime())
            val gap = (resources.displayMetrics.density * 20).toInt()
            v.setPadding(gap + edges.left, edges.top, gap + edges.right, edges.bottom + gap)
            insets
        }
        setContentView(header)
        status = TextView(this).apply { text = "云同步 · 正在读取状态…"; textSize = 16f; header.addView(this) }
        notice = TextView(this).apply { accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE; header.addView(this) }
        header.addView(scroll, LinearLayout.LayoutParams(-1, 0, 1f))
        action("立即同步") { runCommand("syncNow") }
        action("取消当前同步") { runCommand("syncCancel") }
        text("同步范围", true)
        text("基础内容始终同步。关闭可选项会保留已有的云端副本。")
        history = CheckBox(this).apply { text = "历史与活动"; panel.addView(this) }
        secrets = CheckBox(this).apply { text = "渠道与服务密钥"; panel.addView(this) }
        action("应用范围") { runCommand("syncSetScopes", scopes()) { runCommand("syncNow") } }
        text("选择服务", true)
        action("GitHub 登录") { login() }
        action("取消登录") { cancelLogin() }
        action("使用官方 WebDAV") { runCommand("syncConfigureOfficial", scopes()) }
        val url = field("自建 HTTPS WebDAV 父目录")
        val user = field("用户名，使用令牌时留空")
        val password = field("密码或令牌", true)
        fun dav() = JSONObject().put("url", url.text.toString()).put("username", user.text.toString()).put("password", password.text.toString())
        action("测试连接") { runCommand("syncProbeWebdav", dav()) { notice.text = "连接测试通过" } }
        action("使用自建 WebDAV") { runCommand("syncConfigureCustomWebdav", dav().put("scopes", scopes().get("scopes"))) { password.text.clear() } }
        text("本机保护", true)
        val pass = field("本机口令（可选，12–512 字节）", true)
        action("解锁") { runCommand("syncUnlock", JSONObject().put("passphrase", pass.takeSecret())) }
        action("锁定") { runCommand("syncLock") }
        val next = field("新口令，留空则移除额外口令", true)
        action("更改口令") { runCommand("syncChangeLocalPassphrase", JSONObject().put("old", pass.optional()).put("new", next.optional())) }
        action("创建新资料库") {
            if (!busy) {
                guard.isEnabled = true
                runCommand("syncCreateVault", JSONObject().put("passphrase", pass.optional())) { displayPhrase(it as JSONObject) }
            }
        }
        text("加入与批准设备", true)
        pairing = text("").apply { setTextIsSelectable(true) }
        val address = field("可信设备提供的库地址")
        val pin = field("可信记录（原始 JSON）")
        action("生成配对请求") {
            runCommand("syncPairingRequest", JSONObject().put("vaultAddress", address.text.toString()).put("remotePin", pin.text.toString())) {
                val result = it as JSONObject
                showTransfer("完整指纹与请求", result.getString("deviceFingerprint") + "\n\n" + result.getString("requestJson"))
            }
        }
        val request = field("新设备的请求 JSON")
        val fingerprint = field("通过独立渠道核对完整指纹后输入")
        action("批准设备") {
            runCommand("syncApproveDevice", JSONObject().put("requestJson", request.text.toString()).put("verifiedFingerprint", fingerprint.text.toString())) {
                showTransfer("签名回执", it as String)
            }
        }
        val receipt = field("签名回执 JSON")
        action("凭回执加入") { runCommand("syncEnrollDevice", JSONObject().put("receiptJson", receipt.text.toString()).put("passphrase", pass.optional())) }
        action("管理设备与补发回执") { devices() }
        action("逐项解决冲突") { conflicts() }
        text("用离线保存的恢复词恢复", true)
        text("没有回执时，首次恢复无法识别服务器提供的旧版本。请用下方按键输入。")
        val count = text("0 / 72")
        for (row in listOf("0123","4567","89AB","CDEF","←")) {
            panel.addView(LinearLayout(this).apply {
                for (symbol in row) addView(Button(context).apply {
                    text = symbol.toString()
                    setOnClickListener {
                        if (symbol == '←') recovery = recovery.dropLast(1)
                        else if (recovery.length < 72) recovery += symbol
                        count.text = "${recovery.length} / 72"
                    }
                }, LinearLayout.LayoutParams(0, -2, 1f))
            })
        }
        action("恢复资料库") {
            if (!busy) {
                runCommand("syncRecoverWithPhrase", JSONObject().put("recoveryPhrase", recovery).put("receiptJson", receipt.optional()).put("passphrase", pass.optional()))
                recovery = ""; count.text = "0 / 72"
            }
        }
        text("维护与本地恢复", true)
        action("检查本地恢复状态") { runCommand("localSyncRecoveryStatus") { localReport(it as JSONObject) } }
        action("轮换密钥") { confirm("确认轮换资料库密钥？") { runCommand("syncRotateKeys") } }
        action("建立检查点") { runCommand("syncCheckpoint") }
        action("整理远端旧数据") { confirm("确认清理已失效的远端数据？") { runCommand("syncCollectGarbage") } }
        action("断开同步") { confirm("仅清除此设备的同步状态，保留本地数据、账号与远端库。") {
            runCommand("syncDisconnect", JSONObject().put("clearLocalSyncStateOnly", true)) { scopesLoaded = false }
        } }
        action("退出 GitHub 账号") { confirm("确认退出 GitHub？") { runCommand("signOutAccount") } }
        subscription = NativeCoreEvents.observe(this)
        refresh()
    }

    override fun onDestroy() {
        timer.removeCallbacksAndMessages(null)
        flow?.let { id -> NativeRuntime.invoke(NativeRuntime.openScreenScope(), "githubCancelDeviceFlow", JSONObject().put("flowId", id), { Unit }) {} }
        scope.close()
        subscription.close()
        recovery = ""
        phraseDialog?.dismiss()
        review?.dismiss()
        super.onDestroy()
    }
}
