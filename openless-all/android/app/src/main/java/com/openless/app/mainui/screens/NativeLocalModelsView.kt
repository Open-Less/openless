package com.openless.app.mainui.screens

import android.app.Activity
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** A view-owned poll observes the process-owned download; leaving the screen does not cancel it. */
internal class NativeLocalModelsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val main = Handler(Looper.getMainLooper())
    private val copy = MainUiCopy()
    private val list = MainUiViews.column(activity)
    private val notice = MainUiViews.text(activity, "", 14f, theme.secondaryText)
    private var snapshot: Snapshot? = null
    private var closed = false
    private var reading = false
    private var dialog: NativeSheetDialog? = null
    private val mirrors = mutableMapOf<String, String?>()
    private var displayedProgress: Pair<android.widget.TextView, NativeLevelMeter>? = null
    val hasModal get() = dialog?.isShowing == true
    var busy = false
        private set
    private val poll = Runnable { refresh() }
    private data class Progress(val id: String, val phase: String, val bytes: Long, val total: Long) {
        val active get() = phase in setOf("downloading", "cancelling")
    }
    private data class Snapshot(val models: List<NativeLocalModel>, val active: String?, val fallback: Boolean,
                                val fallbackModel: String, val download: Progress?)
    private fun t(zh: String, en: String) = copy.text(zh, en)
    init {
        orientation = VERTICAL
        addView(notice, LayoutParams(-1, -2))
        addView(list, LayoutParams(-1, -2))
        refresh()
    }
    fun close() { closed = true; main.removeCallbacks(poll); dialog?.dismiss(); scope.close() }
    private fun refresh() {
        if (closed || reading || busy) return
        if ("get_native_local_models" !in caps.commands) {
            if ("list_local_models" in caps.commands) readLegacyCatalog()
            else notice.text = t("此版本暂不支持本地语音模型管理。", "Local speech model management is not available in this version.")
            return
        }
        reading = true
        gateway.invoke(scope, "get_native_local_models", decode = { value ->
            val data = value as JSONObject
            val progress = data.optJSONObject("download")?.let { p ->
                Progress(p.getString("modelId"), p.getString("phase"), p.getLong("bytesDownloaded"), p.getLong("bytesTotal"))
            }
            Snapshot(NativeScreenData.localModels(data.getJSONArray("models")),
                if (data.isNull("activeModel")) null else data.getString("activeModel"), data.getBoolean("fallbackEnabled"),
                data.getString("fallbackModel"), progress)
        }) { reply ->
            if (closed) return@invoke
            reading = false
            reply.fold({ data ->
                val previous = snapshot
                snapshot = data
                // A failed in-flight read must not keep destructive controls based on stale state.
                if (previous != data && !busy && dialog?.isShowing != true) {
                    val current = data.download
                    val before = previous?.download
                    val meter = displayedProgress
                    val sameJob = current != null && before?.active == true && current.active && before.id == current.id
                    if (previous != null && current != null && sameJob && meter != null &&
                        previous.copy(download = current, models = previous.models.map { model ->
                            if (model.modelId == current.id) model.copy(downloadedBytes = data.models.firstOrNull { it.modelId == current.id }?.downloadedBytes ?: model.downloadedBytes) else model
                        }) == data && before?.phase == current.phase) {
                        updateProgress(current, meter.first, meter.second)
                    } else render(data)
                }
            }, {
                snapshot = null
                notice.text = t("无法读取模型状态，请刷新。", "Could not read model status. Refresh to retry.")
                notice.visibility = View.VISIBLE
                list.removeAllViews()
                action(list, t("刷新状态", "Refresh status")) { refresh() }
            })
            schedule()
        }
    }
    private fun readLegacyCatalog() {
        reading = true
        notice.text = t("正在读取模型目录…", "Loading model catalog…")
        notice.visibility = View.VISIBLE
        gateway.invoke(scope, "list_local_models", decode = NativeScreenData::localModels) { reply ->
            if (closed) return@invoke
            reading = false; list.removeAllViews()
            reply.fold({ models ->
                notice.text = ""
                val group = MainSettingsGroup(activity, t("本地模型目录", "Local model catalog"), theme)
                list.addView(group, LayoutParams(-1, -2))
                if (models.isEmpty()) group.rows.addView(MainUiViews.text(activity, t("暂无模型目录条目", "No model catalog entries"), 14f, theme.secondaryText))
                for (model in models) group.addRow(MainSettingsRow(activity, model.displayName,
                    when { model.installed -> t("已安装", "Installed"); model.downloadedBytes > 0 -> t("下载未完成", "Partial download"); else -> t("未安装", "Not installed") },
                    listOfNotNull(NativeSettingsCopy(copy).runtime(model.runtime), model.sizeBytes?.let(NativeModelFormatting::bytes)).joinToString(" · "),
                    theme = theme, glyph = SettingsGlyph.WAVE))
                group.footer(t("当前版本仅提供只读模型目录，暂不支持下载、删除或切换模型。", "This version provides a read-only catalog; downloading, deleting and switching models are unavailable."))
            }, {
                notice.text = t("无法读取模型目录，请刷新重试。", "Could not read model catalog; refresh to retry.")
            })
            action(list, t("刷新状态", "Refresh status")) { refresh() }
        }
    }
    private fun schedule() {
        main.removeCallbacks(poll)
        if (!closed && snapshot?.download?.active == true) main.postDelayed(poll, 1200L)
    }
    private fun action(parent: LinearLayout, label: String, enabled: Boolean = true, tap: () -> Unit) {
        parent.addView(MainUiViews.action(activity, label, theme, false) {
            if (!busy && !closed && dialog?.isShowing != true) tap()
        }.apply { isEnabled = enabled }, LayoutParams(-1, -2).apply { topMargin = activity.dp(6) })
    }
    private fun card(parent: LinearLayout, title: String) = MainUiViews.card(activity, theme).apply {
        addView(MainUiViews.text(activity, title, 17f, theme.text, true))
        parent.addView(this, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(12) })
    }
    private fun render(data: Snapshot) {
        list.removeAllViews()
        displayedProgress = null
        notice.visibility = if (notice.text.isEmpty()) View.GONE else View.VISIBLE
        val options = MainSettingsGroup(activity, t("下载与识别偏好", "Download and recognition preferences"), theme)
        list.addView(options, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(MainUiSpace.SECTION) })
        val toggle = NativeSwitch(activity, theme).apply {
            text = t("云端识别失败时使用本地模型", "Use local model if cloud ASR fails")
            isChecked = data.fallback
            isEnabled = "update_setting_fields" in caps.commands && "get_settings_snapshot" in caps.commands && (data.fallback || data.models.any { it.modelId == data.fallbackModel && it.installed })
            setOnCheckedChangeListener { _, enabled -> if (!busy && !closed) saveFallback(enabled) }
        }
        options.addControl(toggle)
        val fallbackName = data.models.firstOrNull { it.modelId == data.fallbackModel }?.displayName
            ?: t("尚未选择可用模型", "No available model selected")
        options.addRow(MainSettingsRow(activity, t("备用模型：$fallbackName", "Fallback model: $fallbackName"), theme = theme, glyph = SettingsGlyph.LEAF))
        options.footer(t("备用模型需要先下载。正在使用或作为备用的模型，须停用后才能删除。", "Download the fallback model first. Disable an active or reserved fallback model before deleting it."))
        action(list, t("刷新状态", "Refresh status")) { snapshot = null; refresh() }
        for (model in data.models) {
            val item = card(list, model.displayName)
            val state = data.download?.takeIf { it.id == model.modelId }
            val selected = model.modelId == data.active
            val label = when {
                selected && model.installed -> t("当前使用", "Current model")
                selected -> t("已选中，文件缺失", "Selected; model files missing")
                model.installed -> t("已安装", "Installed")
                state?.phase == "failed" -> t("下载失败，可重试", "Download failed; retry available")
                state?.phase == "cancelled" -> t("下载已取消", "Download cancelled")
                model.downloadedBytes > 0 -> t("部分下载", "Partially downloaded")
                else -> t("未安装", "Not installed")
            }
            item.addView(MainUiViews.text(activity, label, 14f, if (selected) theme.accent else theme.secondaryText))
            val metadata = listOfNotNull(NativeSettingsCopy(copy).runtime(model.runtime), model.sizeBytes?.let(NativeModelFormatting::bytes)).joinToString(" · ")
            item.addView(MainUiViews.text(activity, metadata, 13f, theme.secondaryText))
            if (state?.active == true) {
                val cancelled = state.phase == "cancelling"
                val detail = MainUiViews.text(activity, "", 14f, theme.secondaryText)
                val meter = NativeLevelMeter(activity, theme)
                displayedProgress = detail to meter
                updateProgress(state, detail, meter)
                item.addView(detail)
                item.addView(meter, LayoutParams(-1, activity.dp(10)))
                action(item, t("取消下载", "Cancel download"), !cancelled && "cancel_native_model_download" in caps.commands) { operate("cancel_native_model_download", model) }
                continue
            }
            val available = data.download?.active != true
            if (!model.installed) {
                val sources = listOf(null) + model.supportedMirrors
                val selectedMirror = mirrors[model.modelId]?.takeIf { it in model.supportedMirrors }
                mirrors[model.modelId] = selectedMirror
                if (sources.size > 1) item.addView(NativeOptionPicker(activity, t("下载源", "Download source"), sources.map { source -> when (source) {
                    null -> t("推荐下载源", "Recommended source")
                    "huggingface" -> "Hugging Face"
                    "hf-mirror" -> "HF Mirror"
                    "modelscope" -> "ModelScope"
                    else -> "GitHub Releases"
                } }, theme, initial = sources.indexOf(selectedMirror)) { index -> mirrors[model.modelId] = sources[index] }
                    .apply { isEnabled = available && "start_native_model_download" in caps.commands })
                if (selected) action(item, t("停止使用本地模型", "Disable local model"), available && "disable_native_model" in caps.commands) { operate("disable_native_model", model) }
                action(item, if (model.downloadedBytes > 0) t("继续下载", "Resume download") else t("下载", "Download"), available && "start_native_model_download" in caps.commands) { operate("start_native_model_download", model) }
                if (model.downloadedBytes > 0) action(item, t("清理未完成缓存", "Clear partial download"), available && "cleanup_native_model" in caps.commands) {
                    confirm(t("清理未完成的模型文件？", "Clear downloaded partial files?")) { operate("cleanup_native_model", model) }
                }
            } else {
                action(item, if (selected) t("停止使用本地模型", "Disable local model") else t("使用此模型", "Use this model"), available && (if (selected) "disable_native_model" else "activate_native_model") in caps.commands) {
                    operate(if (selected) "disable_native_model" else "activate_native_model", model)
                }
                if (!selected && !(data.fallback && data.fallbackModel == model.modelId)) action(item, t("删除模型", "Delete model"), available && "delete_native_model" in caps.commands) {
                    confirm(t("删除已安装的模型？", "Delete the installed model?")) { operate("delete_native_model", model) }
                }
            }
        }
    }
    private fun updateProgress(state: Progress, detail: android.widget.TextView, meter: NativeLevelMeter) {
        detail.text = when {
            state.phase == "cancelling" -> t("正在取消…", "Cancelling…")
            state.total > 0 -> "${bytes(state.bytes)} / ${bytes(state.total)}"
            else -> t("正在准备下载…", "Preparing download…")
        }
        meter.progress = if (state.total > 0) (state.bytes.toDouble() / state.total * 100).toInt() else 0
    }
    private fun bytes(value: Long) = NativeModelFormatting.bytes(value)
    private fun confirm(label: String, done: () -> Unit) {
        val sheet = NativeSheetDialog.Builder(activity, theme).setTitle(label)
            .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("确认", "Confirm")) { _, _ -> if (!closed) done() }.create()
        dialog = sheet
        sheet.setOnDismissListener { if (dialog === sheet) dialog = null }
        sheet.show()
    }
    private fun setBusy(value: Boolean) {
        busy = value
        fun controls(view: View) {
            if (view is android.widget.Button || view is NativeSwitch) view.isEnabled = false
            if (view is android.view.ViewGroup) for (i in 0 until view.childCount) controls(view.getChildAt(i))
        }
        if (value) controls(list)
    }
    private fun operate(command: String, model: NativeLocalModel) {
        if (busy || closed || command !in caps.commands) return
        setBusy(true)
        notice.text = t("正在处理…", "Working…")
        notice.visibility = View.VISIBLE
        val args = JSONObject().put("modelId", model.modelId)
        if (command == "start_native_model_download") mirrors[model.modelId]?.takeIf { it in model.supportedMirrors }?.let { args.put("mirror", it) }
        gateway.invoke(scope, command, args, { it }) { finish(it.isSuccess) }
    }
    private fun saveFallback(enabled: Boolean) {
        setBusy(true)
        gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { response ->
            val settings = response.getOrNull() ?: return@invoke finish(false)
            val args = JSONObject().put("expectedRevision", settings.revision)
                .put("edits", JSONObject().put("/localAsrFallbackEnabled", enabled))
            gateway.invoke(scope, "update_setting_fields", args, NativeScreenData::settingsSnapshot) {
                finish(it.getOrNull()?.preferences?.localFallback == enabled)
            }
        }
    }
    private fun finish(success: Boolean) {
        if (closed) return
        setBusy(false)
        snapshot = null
        notice.text = if (success) "" else t("操作未确认。请检查状态后再重试。", "Operation not confirmed. Check the status before retrying.")
        refresh()
    }
}
