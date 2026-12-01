package com.openless.app.mainui.screens

import android.app.Activity
import android.app.AlertDialog
import android.content.DialogInterface
import android.content.Intent
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.capture.MainRecordingPort
import com.openless.app.mainui.capture.MainRecordingCard
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeRuntime
import com.openless.app.OpenLessOverlayService
import com.openless.app.OpenLessAccessibilityService
import com.openless.app.OpenLessShizukuBridge
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** One visible route's Views/requests. dispose closes only its scope, never the process host. */
class NativeMainScreen(
    private val activity: Activity,
    private val gateway: NativeUiGateway,
    val destination: MainDestination,
    private val section: StyleSection,
    private val capabilities: NativeMainCapabilities,
    private val uncertainMutation: Boolean = false,
    private val recordingPort: MainRecordingPort? = null,
    private val microphoneGranted: Boolean = false,
    private val onRecordingStart: () -> Unit = {},
    private val navigate: (MainDestination) -> Unit,
    private val modalChanged: (Boolean) -> Unit
) {
    private val copy = MainUiCopy()
    private val theme = MainUiTheme.from(activity)
    private val scope = gateway.openScope()
    val scroll = ScrollView(activity).apply { isFillViewport = true; clipToPadding = false }
    private val content = MainUiViews.column(activity, MainUiSpace.PAGE)
    private var dialog: AlertDialog? = null
    private var mutationBusy = false
    private var mutationUncertain = false
    private var disposed = false
    private var viewEpoch = 0L
    private var pendingReads = 0
    private var restoreY: Int? = null
    private var recordingCard: MainRecordingCard? = null
    val hasModal: Boolean get() = dialog != null
    val isBusy: Boolean get() = mutationBusy
    val hasLiveRecording: Boolean get() = recordingCard?.hasLiveRecording == true
    fun bindRecordingPermission(granted: Boolean, pending: Boolean = false, message: String = "") {
        recordingCard?.bindPermission(granted, pending, message)
    }
    private fun t(zh: String, en: String) = copy.text(zh, en)

    init {
        scroll.addView(content)
        scroll.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyScrollRestore() }
        content.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyScrollRestore() }
        scroll.setOnTouchListener { _, event ->
            if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN) restoreY = null
            false
        }
        render()
    }

    fun restoreScroll(position: Int) {
        restoreY = position.coerceAtLeast(0)
        applyScrollRestore()
    }
    private fun applyScrollRestore() {
        if (pendingReads != 0) return
        val y = restoreY ?: return
        scroll.post {
            if (!disposed && restoreY == y && !scroll.isLayoutRequested && !content.isLayoutRequested && scroll.height > 0) {
                scroll.scrollTo(0, y)
                restoreY = null
            }
        }
    }

    fun setBottomClearance(px: Int) {
        scroll.setPadding(0, 0, 0, px.coerceAtLeast(0))
    }
    fun dispose() {
        disposed = true
        scope.close()
        recordingCard?.close(); recordingCard = null
        dialog?.setOnDismissListener(null)
        dialog?.dismiss(); dialog = null
        modalChanged(false)
    }
    private fun line(value: String, strong: Boolean = false) {
        content.addView(MainUiViews.text(activity, value, if (strong) 17f else 14f,
            if (strong) theme.text else theme.secondaryText, strong),
            LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun card(title: String, subtitle: String = "", onTap: (() -> Unit)? = null) {
        val row = MainProductRow(activity, theme).apply { bind(title, subtitle, onClick = onTap) }
        content.addView(row, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun action(label: String, onClick: () -> Unit) {
        content.addView(MainUiViews.action(activity, label, theme, false, onClick),
            LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun unavailable(zh: String, en: String) { line(t(zh, en)) }
    private fun formatBytes(bytes:Long):String {
        require(bytes>=0)
        if(bytes<1024) return "$bytes B"
        val units=arrayOf("KiB","MiB","GiB"); var value=bytes.toDouble(); var index=0
        while(value>=1024 && index<units.lastIndex){ value/=1024; index++ }
        return String.format(Locale.US,"%.1f %s",value,units[index])
    }
    private fun <T> load(command: String, args: JSONObject = JSONObject(), decode: (Any) -> T,
                         result: (T) -> Unit) {
        if (command !in capabilities.commands) {
            unavailable("此功能尚在原生迁移中，未执行操作。", "This feature is still being ported; no operation was performed.")
            return
        }
        val loading = MainUiViews.text(activity, t("正在读取…", "Loading…"), 14f, theme.secondaryText)
        content.addView(loading)
        val epoch = viewEpoch
        pendingReads++
        gateway.invoke(scope, command, args, decode) { reply ->
            if (disposed || epoch != viewEpoch) return@invoke
            content.removeView(loading)
            reply.fold(onSuccess = result, onFailure = {
                line(t("读取失败，请重试。", "Could not load. Please retry."))
                action(t("重新读取", "Retry")) { render() }
            })
            pendingReads--
            applyScrollRestore()
        }
    }
    private fun render() {
        if (disposed || hasModal) return
        // Reject results from previous retries, not only results from previous routes.
        viewEpoch++
        mutationUncertain = false
        pendingReads = 0
        recordingCard?.close(); recordingCard = null
        content.removeAllViews()
        content.addView(MainUiViews.heading(activity, title(), theme), LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(20) })
        if (uncertainMutation) line(t("离开前的保存可能已经执行。本页已重新读取数据，请核对后再操作，不会自动重试。", "A save from the previous screen may already have completed. Data has been reloaded; check before acting. It will not be retried automatically."))
        when (destination) {
            MainDestination.OVERVIEW -> overview()
            MainDestination.HISTORY -> history()
            MainDestination.VOCABULARY -> vocabulary()
            MainDestination.SETTINGS -> settings()
            MainDestination.STYLE -> styles()
        }
    }
    private fun title(): String = when (destination) {
        MainDestination.OVERVIEW -> "OpenLess"
        MainDestination.HISTORY -> t("历史记录", "History")
        MainDestination.VOCABULARY -> t("词典", "Vocabulary")
        MainDestination.SETTINGS -> t("设置", "Settings")
        MainDestination.STYLE -> when (section) {
            StyleSection.MY_STYLES -> t("我的风格", "My styles")
            StyleSection.MARKETPLACE -> t("风格市场", "Marketplace")
            StyleSection.TRANSLATION -> t("翻译目标", "Translation")
        }
    }
    private fun overview() {
        line(t("原生主界面 · 数据预览阶段", "Native main UI · data preview"), true)
        recordingCard = MainRecordingCard(activity, recordingPort, capabilities.voice, microphoneGranted,
            onStartGesture = onRecordingStart, theme = theme).also { card ->
            content.addView(card, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
        }
        if (!capabilities.readyForDistribution) line(t("当前原生版本尚不能作为用户安装替换包。", "This native build is not ready to replace an installed user application."))
        load("get_host_port_status", decode = { it as JSONObject }) { status ->
            val recorder=status.optString("recorder"); val insertion=status.optString("textInsertion"); val overlay=status.optString("overlayControl")
            card(t("原生端口状态", "Native port status"), listOf(recorder,insertion,overlay).filter{it.isNotBlank()}.joinToString(" · "))
        }
        load("get_history_count", decode = NativeScreenData::retainedCount) { count ->
            card(t("当前保留记录", "Retained records"), count.toString()) { navigate(MainDestination.HISTORY) }
        }
        load("get_activity_stats", decode = NativeScreenData::activity) { days ->
            val today = SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())
            val day = days.firstOrNull { it.date == today }
            if (day == null) line(t("今日暂无活动记录", "No recorded activity today"))
            else {
                card(t("今日输入", "Today"), t("${day.count} 次 · ${day.chars} 字符", "${day.count} sessions · ${day.chars} characters"))
                card(t("今日录音时长", "Recorded duration today"), t("${day.durationMs / 1000} 秒", "${day.durationMs / 1000} seconds"))
            }
        }
        card(t("输入法与悬浮窗", "Keyboard and overlay"),
            t("原有组件保留；未接入的服务明确提示，不自动授权。", "Existing components are retained; unconnected services are clearly marked. No permissions are granted automatically.")) {
            navigate(MainDestination.SETTINGS)
        }
    }
    private fun pageSummary(total: Int, shown: Int) {
        line(t("当前显示 $shown / $total 项", "Showing $shown of $total items"))
        if (shown < total) line(t("此数据预览只展示前100项，后续分页尚未接入。", "This data preview shows the first 100 items; further paging is not yet connected."))
    }
    private fun history() {
        var loaded = 0
        var more: View? = null
        val paged = "get_history_page" in capabilities.commands
        fun request(offset: Int) {
            more?.let { content.removeView(it) }; more = null
            val command = if (paged) "get_history_page" else "get_history"
            val args = if (paged) JSONObject().put("offset", offset).put("limit", 50) else JSONObject()
            val decode: (Any) -> NativeListPage<NativeHistoryRecord> = if (paged) NativeScreenData::historyPage else NativeScreenData::history
            load(command, args, decode) { page ->
                loaded = offset + page.items.size
                line(t("已显示 $loaded / ${page.total} 项", "Showing $loaded of ${page.total} items"))
                if (offset == 0 && page.items.isEmpty()) line(t("暂无保留记录", "No retained records"))
                page.items.forEach { row ->
                    card(NativeScreenData.preview(row.finalText.ifBlank { row.raw }.ifBlank { t("空记录", "Empty record") }), row.createdAt) { historyDetail(row) }
                }
                if (paged && loaded < page.total) {
                    val button=MainUiViews.action(activity,t("加载更多", "Load more"),theme,false){request(loaded)}
                    more=button
                    content.addView(button,LinearLayout.LayoutParams(-1,-2).apply{bottomMargin=activity.dp(12)})
                }
            }
        }
        request(0)
    }
    private fun historyDetail(row: NativeHistoryRecord) {
        val body = MainUiViews.column(activity, 20)
        body.addView(MainUiViews.text(activity, t("结果", "Result"), 17f, theme.text, true))
        body.addView(MainUiViews.text(activity, row.finalText, 16f, theme.text))
        body.addView(MainUiViews.text(activity, t("原文", "Original"), 17f, theme.text, true))
        body.addView(MainUiViews.text(activity, row.raw, 16f, theme.text))
        body.addView(MainUiViews.text(activity,
            when (row.hasAudio) {
                true -> t("该记录含录音；播放、导出及重新处理端口仍在迁移。", "This record has audio; playback, export and reprocessing are still being ported.")
                false -> t("此记录没有录音。", "This record has no recording.")
                null -> t("录音状态尚未确认；未将旧记录判定为无录音。", "Recording availability is unknown for this record.")
            }, 13f, theme.secondaryText))
        val copyOriginal=MainUiViews.action(activity,t("复制原文","Copy original"),theme,false){
            if(row.raw.isNotEmpty()){
                val clipboard=activity.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
                clipboard.setPrimaryClip(android.content.ClipData.newPlainText("OpenLess original",row.raw))
                android.widget.Toast.makeText(activity,t("原文已复制","Original copied"),android.widget.Toast.LENGTH_SHORT).show()
            }
        }
        copyOriginal.isEnabled=row.raw.isNotEmpty(); body.addView(copyOriginal)
        val viewport = ScrollView(activity).apply { addView(body) }
        val copyable=row.finalText.ifBlank { row.raw }
        val shareable=buildString {
            if(row.finalText.isNotBlank()) append(t("结果","Result")).append("\n").append(row.finalText)
            if(row.raw.isNotBlank()) { if(isNotEmpty()) append("\n\n"); append(t("原文","Original")).append("\n").append(row.raw) }
        }
        showDialog(AlertDialog.Builder(activity).setTitle(row.createdAt).setView(viewport)
            .setNeutralButton(t("复制结果", "Copy result")) { _, _ ->
                if (copyable.isNotEmpty()) {
                    val clipboard=activity.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
                    clipboard.setPrimaryClip(android.content.ClipData.newPlainText("OpenLess", copyable))
                    android.widget.Toast.makeText(activity,t("已复制", "Copied"),android.widget.Toast.LENGTH_SHORT).show()
                }
            }
            .setNegativeButton(t("分享文本", "Share text")) { _, _ ->
                if (copyable.isNotEmpty()) {
                    val share=Intent(Intent.ACTION_SEND).apply { type="text/plain"; putExtra(Intent.EXTRA_SUBJECT,"OpenLess ${row.createdAt}"); putExtra(Intent.EXTRA_TEXT,shareable) }
                    activity.startActivity(Intent.createChooser(share,t("分享到…","Share via…")))
                }
            }
            .setPositiveButton(t("完成", "Done"), null).create())
    }
    private fun vocabulary() {
        action(t("添加词条", "Add phrase")) { vocabularyEditor(null) }
        load("list_vocab", decode = NativeScreenData::vocabulary) { page ->
            pageSummary(page.total, page.items.size)
            val rows = page.items
            if (rows.isEmpty()) line(t("还没有词条", "No phrases yet"))
            rows.forEach { row -> card(row.phrase, listOf(row.note,
                if (row.enabled) t("已启用", "Enabled") else t("已停用", "Disabled")).filter { it.isNotBlank() }.joinToString(" · ")) { vocabularyMenu(row) } }
        }
    }
    private fun vocabularyMenu(row: NativeVocabulary) {
        val actions = arrayOf(t("编辑", "Edit"), if (row.enabled) t("停用", "Disable") else t("启用", "Enable"), t("删除", "Delete"))
        val menu = AlertDialog.Builder(activity).setTitle(row.phrase).setItems(actions) { _, which ->
            when (which) {
                0 -> { dialog = null; vocabularyEditor(row) }
                1 -> { dialog = null; confirmMutation(t("更改词条状态？", "Change phrase status?"), "set_vocab_enabled", JSONObject().put("id", row.id).put("enabled", !row.enabled)) }
                2 -> { dialog = null; confirmMutation(t("删除此词条？", "Delete this phrase?"), "remove_vocab", JSONObject().put("id", row.id)) }
            }
        }.create()
        showDialog(menu)
    }
    private fun vocabularyEditor(row: NativeVocabulary?) {
        val fields = MainUiViews.column(activity, 20)
        val phrase = EditText(activity).apply { hint = t("词条", "Phrase"); setText(row?.phrase ?: ""); minHeight = activity.dp(48); contentDescription = hint }
        fields.addView(phrase)
        val note = EditText(activity).apply { hint = t("备注（可选）", "Note (optional)"); minHeight = activity.dp(48); contentDescription = hint }
        if (row == null) fields.addView(note)
        val status = MainUiViews.text(activity, "", 14f, theme.danger)
        fields.addView(status)
        val editor = AlertDialog.Builder(activity).setTitle(if (row == null) t("添加词条", "Add phrase") else t("编辑词条", "Edit phrase"))
            .setView(fields).setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("保存", "Save"), null).create()
        showDialog(editor)
        editor.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val text = phrase.text.toString().trim()
            if (text.isEmpty()) { phrase.error = t("请输入词条", "Enter a phrase"); return@setOnClickListener }
            val command = if (row == null) "add_vocab" else "update_vocab"
            val args = JSONObject().put("phrase", text)
            if (row != null) args.put("id", row.id) else args.put("note", note.text.toString().trim())
            mutate(editor, status, command, args,
                if (row == null) ({ value: Any -> NativeScreenData.createdVocabulary(value); true }) else NativeScreenData::completedMutation)
        }
    }
    private fun confirmMutation(title: String, command: String, args: JSONObject) {
        val status = MainUiViews.text(activity, "", 14f, theme.danger).apply { setPadding(activity.dp(20), activity.dp(12), activity.dp(20), 0) }
        val confirm = AlertDialog.Builder(activity).setTitle(title).setView(status)
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("确认", "Confirm"), null).create()
        showDialog(confirm)
        confirm.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            mutate(confirm, status, command, args, NativeScreenData::completedMutation)
        }
    }
    private fun mutate(owner: AlertDialog, status: android.widget.TextView, command: String, args: JSONObject,
                       decode: (Any) -> Boolean) {
        if (mutationBusy || mutationUncertain || disposed || dialog !== owner || !owner.isShowing) return
        if (command !in capabilities.commands) { status.text = t("此操作尚未迁移，未保存任何更改。", "This operation is not ported; nothing was saved."); return }
        mutationBusy = true
        owner.setCancelable(false); owner.setCanceledOnTouchOutside(false)
        owner.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled = false
        owner.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled = false
        status.text = t("正在保存…", "Saving…")
        gateway.invoke(scope, command, args, decode) { result ->
            if (disposed) return@invoke
            mutationBusy = false
            result.fold(onSuccess = { owner.dismiss(); render() }, onFailure = {
                mutationUncertain = true
                owner.setCancelable(true); owner.setCanceledOnTouchOutside(true)
                // Never replay an uncertain dispatched mutation from this dialog.
                owner.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled = false
                owner.getButton(DialogInterface.BUTTON_NEGATIVE).apply {
                    isEnabled = true
                    text = t("关闭并刷新", "Close and refresh")
                    setOnClickListener { owner.dismiss(); render() }
                }
                status.text = t("未能确认保存。请关闭并刷新检查；本弹窗不会重复发送操作。", "Save could not be confirmed. Close and refresh to check; this dialog will not resend the operation.")
            })
        }
    }
    private fun showDialog(next: AlertDialog) {
        dialog?.dismiss()
        dialog = next
        modalChanged(true)
        next.setOnDismissListener {
            if (dialog === next) { dialog = null; modalChanged(false) }
        }
        next.show()
    }
    private fun styles() {
        if (section != StyleSection.MY_STYLES) {
            unavailable("该分区的市场、导入与翻译写入端口尚在迁移，现有数据没有被清除。", "Marketplace, import and translation mutation ports are still being migrated; existing data has not been cleared.")
            return
        }
        load("list_style_packs", decode = NativeScreenData::styles) { page ->
            pageSummary(page.total, page.items.size)
            val rows = page.items
            if (rows.isEmpty()) line(t("暂无风格包", "No style packs"))
            rows.forEach { card(it.name, it.description + " · " + if (it.enabled) t("已启用", "Enabled") else t("已停用", "Disabled")) }
            unavailable("风格编辑、启用和导入尚未接入；本页只读。", "Style editing, activation and import are not connected; this page is read-only.")
        }
    }
    private fun createChannel(kind:String) {
        if(disposed||hasModal||mutationBusy)return
        val body=MainUiViews.column(activity,20)
        val provider=EditText(activity).apply{hint=t("providerType（例如 openai）","providerType (for example openai)")};body.addView(provider)
        val name=EditText(activity).apply{hint=t("显示名称","Display name")};body.addView(name)
        val status=MainUiViews.text(activity,"",14f,theme.danger);body.addView(status)
        val dialog=AlertDialog.Builder(activity).setTitle(t("添加渠道（仅元数据）","Add channel (metadata only)")).setMessage(t("创建后仍需单独配置凭据；不会读取或生成密钥。","Credentials must be configured separately; no secret is read or generated."))
            .setView(body).setNegativeButton(t("取消","Cancel"),null).setPositiveButton(t("创建","Create"),null).create()
        showDialog(dialog)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val request=runCatching{NativeScreenData.createChannelCommand(kind,provider.text.toString(),name.text.toString())}.getOrElse{status.text=t("providerType和名称不能为空或不支持登录绑定渠道","providerType/name are required; login-bound channels are unsupported");return@setOnClickListener}
            mutate(dialog,status,request.command,request.args){value->value is String && value.isNotBlank()}
        }
    }
    private fun channelActions(kind:String,row:NativeChannel) {
        if(disposed||hasModal||mutationBusy)return
        if(row.provider=="chatgpt_siwc") {
            showDialog(AlertDialog.Builder(activity).setTitle(row.name)
                .setMessage(t("登录绑定渠道的授权清理尚未迁移，本页不会修改该渠道。", "Authorization cleanup for login-bound channels is not connected. This screen will not change this channel."))
                .setPositiveButton(t("关闭", "Close"),null).create());return
        }
        val actions=mutableListOf<NativeChannelAction>()
        val labels=mutableListOf<String>()
        if(row.enabled){actions+=NativeChannelAction.PREFER;labels+=t("设为首选渠道", "Use as preferred channel")}
        actions+=NativeChannelAction.TOGGLE_ENABLED;labels+=if(row.enabled)t("停用渠道", "Disable channel") else t("启用渠道", "Enable channel")
        actions+=NativeChannelAction.RENAME;labels+=t("修改名称", "Rename")
        if(runCatching{NativeScreenData.credentialFields(kind,row)}.getOrDefault(emptyList()).isNotEmpty()) {
            actions+=NativeChannelAction.SET_API_KEY;labels+=t("配置凭据", "Configure credentials")
        }
        actions+=NativeChannelAction.DELETE;labels+=t("删除渠道及其凭据", "Delete channel and credentials")
        val choose=AlertDialog.Builder(activity).setTitle(row.name).setItems(labels.toTypedArray()){_,index ->
            if(disposed)return@setItems
            val action=actions[index]
            if(action==NativeChannelAction.RENAME){renameChannel(kind,row);return@setItems}
            if(action==NativeChannelAction.SET_API_KEY){setChannelApiKey(kind,row);return@setItems}
            val request=NativeScreenData.channelCommand(kind,row,action)
            confirmMutation(if(action==NativeChannelAction.DELETE)t("删除该渠道及保存的凭据？", "Delete this channel and its saved credentials?")
                else if(action==NativeChannelAction.PREFER)t("设为首选？其他渠道和凭据将保留。", "Use as preferred? Other channels and credentials are retained.")
                else if(row.enabled)t("停用该渠道？", "Disable this channel?") else t("启用该渠道？", "Enable this channel?"),request.command,request.args)
        }.setNegativeButton(t("取消", "Cancel"),null).create()
        showDialog(choose)
    }
    private fun setChannelApiKey(kind:String,row:NativeChannel) {
        val fields=runCatching{NativeScreenData.credentialFields(kind,row)}.getOrElse{emptyList()}
        if(fields.isEmpty()) { showDialog(AlertDialog.Builder(activity).setMessage(t("此渠道需要 OAuth、系统登录或 endpoint/model 配置，不能用 API Key 编辑。","This provider requires OAuth, system login, or endpoint/model configuration; API key editing is unavailable.")).setPositiveButton(t("关闭","Close"),null).create()); return }
        val body=MainUiViews.column(activity,20)
        body.addView(MainUiViews.text(activity,t("逐字段保存到加密凭据保险库；不会回显旧密钥。若中途失败，已成功字段会保留并明确提示。","Fields are saved one by one to the encrypted vault; old secrets are never shown. If a later field fails, earlier successful fields remain and the dialog reports partial completion."),14f,theme.secondaryText))
        val inputs=fields.map { field ->
            val input=EditText(activity).apply{
                inputType=if(field.secret) android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD else android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_URI
                hint=field.label;contentDescription=field.label
            }
            body.addView(input);field to input
        }
        val status=MainUiViews.text(activity,"",14f,theme.danger);body.addView(status)
        val dialog=AlertDialog.Builder(activity).setTitle(t("配置渠道凭据","Configure channel credentials")).setView(body).setNegativeButton(t("取消","Cancel"),null).setPositiveButton(t("逐字段保存","Save fields"),null).create()
        showDialog(dialog)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val values=inputs.map{it.first to it.second.text.toString().trim()}
            val empty=values.firstOrNull{it.second.isEmpty()}
            if(empty!=null){inputs.first{it.first==empty.first}.second.error=t("请输入此字段","Enter this field");return@setOnClickListener}
            val commands=values.map{NativeScreenData.credentialCommand(kind,row,it.first,it.second)}
            if(commands.any{it.command !in capabilities.commands}){status.text=t("凭据写入命令尚未迁移，未发送任何字段。","Credential write is not supported by this host; no field was sent.");return@setOnClickListener}
            val positive=dialog.getButton(DialogInterface.BUTTON_POSITIVE)
            val negative=dialog.getButton(DialogInterface.BUTTON_NEGATIVE)
            mutationBusy=true;positive.isEnabled=false;negative.isEnabled=false
            fun submit(index:Int) {
                if(index==commands.size){mutationBusy=false;dialog.dismiss();render();return}
                gateway.invoke(scope,commands[index].command,commands[index].args,{value->value is JSONObject}) { result ->
                    if(disposed)return@invoke
                    result.fold(onSuccess={submit(index+1)},onFailure={
                        mutationBusy=false;dialog.setCancelable(true);negative.isEnabled=true;positive.isEnabled=true;positive.text=t("重试剩余字段","Retry remaining fields");positive.setOnClickListener {
                            mutationBusy=true;positive.isEnabled=false;negative.isEnabled=false;submit(index)
                        };status.text=t("第 ${index+1} 个字段保存失败；之前成功的字段已保留。可重试从该字段继续，不会重新发送已成功字段。","Field ${index+1} failed; earlier successful fields remain. Retry continues from this field and does not resend successful fields.")
                    })
                }
            }
            submit(0)
        }
    }
    private fun renameChannel(kind:String,row:NativeChannel) {
        val body=MainUiViews.column(activity,20)
        val name=EditText(activity).apply{setText(row.name);hint=t("渠道名称", "Channel name")};body.addView(name)
        val status=MainUiViews.text(activity,"",14f,theme.danger);body.addView(status)
        val owner=AlertDialog.Builder(activity).setTitle(t("修改渠道名称", "Rename channel")).setView(body)
            .setNegativeButton(t("取消", "Cancel"),null).setPositiveButton(t("保存", "Save"),null).create()
        showDialog(owner)
        owner.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            if(name.text.toString().trim().isEmpty()){name.error=t("请输入名称", "Enter a name");return@setOnClickListener}
            val request=NativeScreenData.channelCommand(kind,row,NativeChannelAction.RENAME,name.text.toString())
            mutate(owner,status,request.command,request.args,NativeScreenData::completedMutation)
        }
    }
    private fun editTheme(snapshot:NativeSettingsSnapshot) {
        if(disposed||hasModal||mutationBusy)return
        val values=arrayOf("system","light","dark")
        val labels=values.map{when(it){"system"->t("跟随系统","System");"light"->t("浅色","Light");else->t("深色","Dark")}}.toTypedArray()
        var selected=values.indexOf(snapshot.preferences.theme).coerceAtLeast(0)
        val status=MainUiViews.text(activity,"",14f,theme.danger)
        val dialog=AlertDialog.Builder(activity).setTitle(t("外观主题","Appearance theme"))
            .setSingleChoiceItems(labels,selected){_,which->selected=which}
            .setView(status).setNegativeButton(t("取消","Cancel"),null).setPositiveButton(t("保存","Save"),null).create()
        showDialog(dialog)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val args=NativeScreenData.themePatch(snapshot,values[selected])
            if(args.getJSONObject("edits").length()==0){dialog.dismiss();return@setOnClickListener}
            mutate(dialog,status,"update_setting_fields",args){reply->check(NativeScreenData.settingsSnapshot(reply).revision>snapshot.revision);true}
        }
    }
    private fun editRetention(snapshot:NativeSettingsSnapshot) {
        if(disposed||hasModal||mutationBusy)return
        val body=MainUiViews.column(activity,20)
        body.addView(MainUiViews.text(activity,t("按Core保留策略处理记录；缩短保留期限可能移除旧记录。调试录音包含声音，仅在明确需要时开启。", "Core retention policy applies; shortening retention may remove old records. Debug recordings contain audio. Enable only when needed."),14f,theme.secondaryText))
        val days=EditText(activity).apply{
            inputType=android.text.InputType.TYPE_CLASS_NUMBER
            hint=t("保留天数", "Retention days");setText(snapshot.preferences.retentionDays.toString())
        }
        body.addView(days)
        val debug=android.widget.Switch(activity).apply{
            text=t("保留调试录音", "Retain debug audio");isChecked=snapshot.preferences.debugAudio
        }
        body.addView(debug)
        val status=MainUiViews.text(activity,"",14f,theme.danger);body.addView(status)
        val editor=AlertDialog.Builder(activity).setTitle(t("记录与录音保留", "History and audio retention"))
            .setView(body).setNegativeButton(t("取消", "Cancel"),null).setPositiveButton(t("确认保存", "Confirm save"),null).create()
        showDialog(editor)
        editor.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val value=days.text.toString().trim().toIntOrNull()
            if(value==null||value<0){days.error=t("请输入非负整数", "Enter a non-negative integer");return@setOnClickListener}
            val args=NativeScreenData.retentionPatch(snapshot,value,debug.isChecked)
            if(args.getJSONObject("edits").length()==0){editor.dismiss();return@setOnClickListener}
            mutate(editor,status,"update_setting_fields",args) {reply ->
                check(NativeScreenData.settingsSnapshot(reply).revision>snapshot.revision){"Settings save revision did not advance"};true
            }
        }
    }
    private fun overlayActions() {
        val allowed=NativeRuntime.canRunOverlay()
        val labels=arrayOf(t("显示悬浮球","Show overlay"),t("隐藏悬浮球","Hide overlay"))
        showDialog(AlertDialog.Builder(activity).setTitle(t("悬浮窗控制","Overlay controls"))
            .setMessage(if(allowed)t("命令将交给现有悬浮窗服务；不会自动请求权限。","Commands are sent to the existing overlay service; permissions are never requested automatically.") else t("宿主能力或分发状态尚未允许运行；不会发送命令。","Host capability or distribution readiness is not enabled; no command will be sent."))
            .setItems(labels){_,which->
                if(!allowed)return@setItems
                val action=if(which==0)OpenLessOverlayService.ACTION_SHOW else OpenLessOverlayService.ACTION_HIDE
                runCatching{activity.startService(Intent(activity,OpenLessOverlayService::class.java).setAction(action))}
                    .onFailure{showDialog(AlertDialog.Builder(activity).setMessage(t("悬浮窗命令未被接受。","Overlay command was not accepted.")).setPositiveButton(t("关闭","Close"),null).create())}
            }.setNegativeButton(t("取消","Cancel"),null).create())
    }
    private fun settings() {
        line(t("读取真实设置，不改变权限或后台服务。", "Reads actual settings without changing permissions or background services."))
        load("get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { snapshot ->
            val prefs=snapshot.preferences
            card(t("外观", "Appearance"), prefs.theme) {editTheme(snapshot)}
            card(t("历史保留天数", "History retention days"), prefs.retentionDays.toString()) {editRetention(snapshot)}
            card(t("保留调试录音", "Retain debug audio"), if (prefs.debugAudio) t("开", "On") else t("关", "Off")) {editRetention(snapshot)}
        }
        for (kind in listOf("asr", "llm")) {
            load("list_channels", JSONObject().put("kind", kind), NativeScreenData::channels) { page ->
                pageSummary(page.total, page.items.size)
                val channels = page.items
                line(if (kind == "asr") t("已添加转写渠道", "Added transcription channels") else t("已添加润色渠道", "Added polishing channels"), true)
                content.addView(MainUiViews.action(activity,t("添加渠道", "Add channel"),theme,false){createChannel(kind)})
                if (channels.isEmpty()) line(t("没有已添加渠道", "No added channels"))
                val preferred=channels.firstOrNull{it.enabled}?.id
                channels.forEach { row ->
                    val state=if(!row.enabled)t("已停用", "Disabled") else if(row.id==preferred)t("首选", "Preferred") else t("已启用", "Enabled")
                    card(row.name,row.provider+" · "+state){channelActions(kind,row)}
                }
            }
        }
        load("get_credentials", decode = NativeScreenData::credentials) { status ->
            line(t("凭据状态（仅显示是否已配置，不读取密钥）", "Credential status (configured state only; secret values are never read)"), true)
            card(t("转写渠道", "ASR channel"), listOf(status.activeAsrProvider.ifBlank { t("未选择", "Not selected") }, if(status.asrConfigured)t("已配置", "Configured") else t("未配置", "Not configured")).joinToString(" · "))
            card(t("润色渠道", "LLM channel"), listOf(status.activeLlmProvider.ifBlank { t("未选择", "Not selected") }, if(status.llmConfigured)t("已配置", "Configured") else t("未配置", "Not configured")).joinToString(" · "))
            if(status.pipelineMode=="multimodal") card(t("多模态渠道", "Omni channel"), if(status.omniConfigured)t("已配置", "Configured") else t("未配置", "Not configured"))
        }
        for(kind in listOf("asr","llm")) load("list_provider_descriptors",JSONObject().put("kind",kind),NativeScreenData::providerDescriptors) { descriptors ->
            line(if(kind=="asr")t("可用转写渠道类型", "Available ASR channel types") else t("可用润色渠道类型", "Available LLM channel types"),true)
            descriptors.take(20).forEach { descriptor -> card(descriptor.providerType,descriptor.labelKey+" · "+descriptor.authRequirement) }
        }
        load("list_local_models", decode=NativeScreenData::localModels) { models ->
            line(t("本地模型（只读状态）", "Local models (read-only status)"), true)
            if(models.isEmpty()) line(t("暂无模型目录条目", "No model catalog entries"))
            models.forEach { model ->
                val state=if(model.installed)t("已安装","Installed") else if(model.downloadedBytes>0)t("下载未完成","Partial download") else t("未安装","Not installed")
                val size=model.sizeBytes?.let{formatBytes(it)}
                val downloaded=model.downloadedBytes.takeIf{it>0}?.let{formatBytes(it)}
                card(model.displayName, listOf(model.runtime,model.modelId,state,size?.let{t("大小 $it","Size $it")},downloaded?.let{t("已下载 $it","Downloaded $it")}).filterNotNull().joinToString(" · "))
            }
            line(t("模型下载、删除和激活尚未开放；此页不会伪造成功或修改模型文件。", "Model download, deletion and activation are not enabled; this page never fakes success or modifies model files."))
        }
        unavailable("渠道凭据基础写入已迁移；网络测试/激活、语音、模型下载/删除/激活、悬浮窗、无障碍/Shizuku、账户同步、更新与文件服务仍在原生迁移；未执行或自动授权这些操作。", "Basic channel credential writes are ported; network testing/activation, voice, model download/deletion/activation, overlays, accessibility/Shizuku, account sync, updates and file services are still being ported. These actions have not been performed or authorized automatically.")
        val overlayGranted=android.provider.Settings.canDrawOverlays(activity)
        card(t("悬浮窗权限", "Overlay permission"), if(overlayGranted)t("系统权限已允许", "System permission allowed") else t("尚未允许", "Not allowed")) {
            if(!overlayGranted){
                runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION, android.net.Uri.parse("package:${activity.packageName}"))) }
                    .onFailure { activity.startActivity(Intent(android.provider.Settings.ACTION_SETTINGS)) }
            }
        }
        val accessibilityEnabled=runCatching {
            val manager=activity.getSystemService(android.content.Context.ACCESSIBILITY_SERVICE) as android.view.accessibility.AccessibilityManager
            manager.getEnabledAccessibilityServiceList(android.accessibilityservice.AccessibilityServiceInfo.FEEDBACK_ALL_MASK).any { info ->
                info.resolveInfo?.serviceInfo?.packageName==activity.packageName && info.resolveInfo?.serviceInfo?.name==OpenLessAccessibilityService::class.java.name
            }
        }.getOrDefault(false)
        card(t("无障碍服务", "Accessibility service"), listOf(if(accessibilityEnabled)t("已启用","Enabled") else t("未启用","Not enabled"),t("用于严格绑定外部编辑器目标；不会自动启用。", "Used for strict external-editor targeting; never enabled automatically.")).joinToString(" · ")) {
            runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
        }
        val shizukuStatus=runCatching{JSONObject(OpenLessShizukuBridge.getStatusJson(activity))}.getOrNull()
        if(shizukuStatus!=null){
            val state=shizukuStatus.optString("state").ifBlank{ "unknown" }
            val operational=shizukuStatus.optJSONObject("accessibility")?.optBoolean("operational",false)==true
            card(t("Shizuku 状态", "Shizuku status"), listOf(state,if(operational)t("插入诊断可用","Insertion diagnostics available") else t("未就绪","Not ready")).joinToString(" · ")) {
                val labels=arrayOf(t("请求 Shizuku 权限","Request Shizuku permission"),t("打开 Shizuku 管理器","Open Shizuku manager"))
                showDialog(AlertDialog.Builder(activity).setTitle(t("Shizuku 操作","Shizuku actions")).setItems(labels){_,which ->
                    if(which==0) OpenLessShizukuBridge.requestPermission(activity) else OpenLessShizukuBridge.openShizukuApp(activity)
                }.setNegativeButton(t("取消","Cancel"),null).create())
            }
        }
        val enabledImes=android.provider.Settings.Secure.getString(activity.contentResolver,android.provider.Settings.Secure.ENABLED_INPUT_METHODS).orEmpty()
        val defaultIme=android.provider.Settings.Secure.getString(activity.contentResolver,android.provider.Settings.Secure.DEFAULT_INPUT_METHOD).orEmpty()
        val imeToken="${activity.packageName}/"
        val imeEnabled=enabledImes.split(':').any{it.startsWith(imeToken)}
        val imeDefault=defaultIme.startsWith(imeToken)
        card(t("输入法状态", "IME status"), listOf(if(imeEnabled)t("已启用","Enabled") else t("未启用","Not enabled"),if(imeDefault)t("当前默认","Default") else t("非默认","Not default")).joinToString(" · ")) {
            runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_INPUT_METHOD_SETTINGS)) }
        }
        val microphoneGranted=androidx.core.content.ContextCompat.checkSelfPermission(activity,android.Manifest.permission.RECORD_AUDIO)==android.content.pm.PackageManager.PERMISSION_GRANTED
        card(t("麦克风权限", "Microphone permission"), if(microphoneGranted)t("已允许","Allowed") else t("未允许","Not allowed")) {
            if(!microphoneGranted){
                runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,android.net.Uri.parse("package:${activity.packageName}"))) }
            }
        }
        val powerManager=activity.getSystemService(android.content.Context.POWER_SERVICE) as android.os.PowerManager
        val batteryExempt=runCatching{powerManager.isIgnoringBatteryOptimizations(activity.packageName)}.getOrDefault(true)
        card(t("后台电池限制", "Background battery restriction"), if(batteryExempt)t("已豁免","Exempt") else t("受限制","Restricted")) {
            if(!batteryExempt){
                runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,android.net.Uri.parse("package:${activity.packageName}"))) }
            }
        }
        val notificationsEnabled=runCatching{(activity.getSystemService(android.content.Context.NOTIFICATION_SERVICE) as android.app.NotificationManager).areNotificationsEnabled()}.getOrDefault(true)
        card(t("通知权限", "Notification permission"), if(notificationsEnabled)t("已允许","Allowed") else t("未允许","Not allowed")) {
            if(!notificationsEnabled){
                runCatching { activity.startActivity(Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE,activity.packageName)) }
            }
        }
        val overlay=OpenLessOverlayService.overlayDiagnostics()
        val geometry=if(overlay.visible)t("根=${overlay.rootCount} · (${overlay.x},${overlay.y}) · ${overlay.widthDp.toInt()}×${overlay.heightDp.toInt()}dp","roots=${overlay.rootCount} · (${overlay.x},${overlay.y}) · ${overlay.widthDp.toInt()}×${overlay.heightDp.toInt()}dp") else t("无已附着悬浮球根节点","No attached overlay root")
        val overlayState=listOf(if(NativeRuntime.canRunOverlay())t("宿主已允许","Host allowed") else t("宿主未允许","Host not allowed"),if(overlayGranted)t("权限已允许","Permission allowed") else t("权限未允许","Permission not allowed"),if(OpenLessOverlayService.instance!=null)t("服务运行中","Service running") else t("服务未运行","Service stopped"),if(overlay.visible)t("悬浮球已显示","Overlay visible") else t("悬浮球未显示","Overlay hidden")).joinToString(" · ")
        card(t("悬浮窗运行状态", "Overlay runtime status"), "$overlayState · $geometry"){overlayActions()}
        line(if (capabilities.overlay) t("宿主报告悬浮窗能力；本页尚未接入控制。", "Host reports overlay support; this page has no overlay controls yet.")
            else t("当前原生宿主尚未实现悬浮窗端口，原有源码保留。", "The native host overlay port is not implemented; existing source is retained."))
    }
}
