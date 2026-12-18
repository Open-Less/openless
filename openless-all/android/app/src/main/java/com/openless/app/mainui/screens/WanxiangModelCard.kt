package com.openless.app.mainui.screens

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.widget.LinearLayout
import android.widget.ProgressBar
import com.openless.app.WanxiangModelDownload
import com.openless.app.WanxiangModelStore
import com.openless.app.WanxiangModels
import com.openless.app.mainui.components.*
import java.util.Locale

/** Poll only while attached; the process-owned download survives navigation/rotation. */
internal class WanxiangModelCard(context: Context, theme: MainUiTheme,
    private val manager: WanxiangModelDownload = WanxiangModels.get(context)
) : LinearLayout(context) {
    private fun t(zh: String, en: String, ja: String) = when (Locale.getDefault().language) {
        "zh" -> zh; "ja" -> ja; else -> en
    }
    private val handler = Handler(Looper.getMainLooper())
    private val status = MainUiViews.text(context, "", 14f, theme.secondaryText)
    private val progress = ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal).apply {
        max = 1000; tag = "wanxiang_progress"
    }
    private val action = MainUiViews.action(context, "", theme) {
        if (manager.state.phase == WanxiangModelDownload.Phase.DOWNLOADING) manager.cancel() else manager.download()
        render()
    }.apply { tag = "wanxiang_download" }
    private val delete = MainUiViews.action(context, t("删除并释放空间", "Delete and free space", "削除して容量を解放"), theme, false) {
        manager.delete(); render()
    }.apply { tag = "wanxiang_delete" }
    private val update = object : Runnable {
        override fun run() { render(); handler.postDelayed(this, 200) }
    }
    init {
        orientation = VERTICAL
        tag = "wanxiang_model_card"
        val group = MainSettingsGroup(context, t("万象整句模型", "Wanxiang sentence model", "万象 文全体モデル"), theme)
        val content = MainUiViews.column(context, 16)
        content.addView(MainUiViews.text(context, t(
            "可选离线整句语言模型，未下载不影响基础离线输入。约 384 MB；下载后自动校验并重新部署 Rime。",
            "Optional offline sentence language model. Basic offline input works without downloading it. ~384 MB; verified and Rime redeployed automatically.",
            "任意のオフライン文全体言語モデル。未ダウンロードでも基本のオフライン入力は使えます。約384 MB。検証後に Rime を自動で再配備します。"), 14f, theme.secondaryText))
        content.addView(MainUiViews.text(context, "rime-wanxiang / RIME-LMDG → amzxyz/rime-wanxiang-data · LTS\n${WanxiangModelStore.URL}\nSHA-256: ${WanxiangModelStore.SHA256}", 12f, theme.secondaryText).apply {
            setTextIsSelectable(true)
        })
        content.addView(MainUiViews.action(context, t("模型许可与声明", "Model license and notices", "モデルのライセンスと告知"), theme, false) {
            val notices = listOf("wanxiang-LICENSE", "wanxiang-LICENSE-SCOPE.md", "wanxiang-NOTICE.md").joinToString("\n\n") { name ->
                context.assets.open("wanxiang-licenses/$name").bufferedReader().use { it.readText() }
            }
            NativeSheetDialog.Builder(context, theme).setTitle(t("模型许可与声明", "Model license and notices", "モデルのライセンスと告知"))
                .setMessage(notices).setPositiveButton(t("关闭", "Close", "閉じる"), null).create().show()
        })
        content.addView(status)
        content.addView(progress, LayoutParams(-1, context.dp(12)))
        content.addView(action, LayoutParams(-1, -2))
        content.addView(delete, LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        group.addControl(content)
        group.footer(t("下载仅在本机保存；取消或失败不会安装半截文件。整句评分用于事务拼音解码，基础输入不依赖此模型。",
            "Stored locally only; cancelled/failed downloads never install partial files. Sentence scoring is used by transactional Pinyin; basic input does not require it.",
            "本機にのみ保存。中止・失敗時に不完全なファイルは導入しません。文全体の評価は実験的なピンイン入力で使われ、基本入力には不要です。"))
        addView(group, LayoutParams(-1, -2))
        render()
    }
    private fun render() {
        val state = manager.state
        val phase = state.phase
        val busy = phase in setOf(WanxiangModelDownload.Phase.CHECKING, WanxiangModelDownload.Phase.INSTALLING, WanxiangModelDownload.Phase.DELETING)
        status.text = when (phase) {
            WanxiangModelDownload.Phase.CHECKING -> t("正在检查模型…", "Checking model…", "モデルを確認中…")
            WanxiangModelDownload.Phase.ABSENT -> t("未下载 · 基础离线输入可用", "Not downloaded · basic offline input available", "未ダウンロード・基本オフライン入力は使用可能")
            WanxiangModelDownload.Phase.DOWNLOADING -> t("下载中", "Downloading", "ダウンロード中") + " · ${state.bytes / 1_000_000} / ${WanxiangModelStore.SIZE / 1_000_000} MB (${state.bytes * 100 / WanxiangModelStore.SIZE}%)"
            WanxiangModelDownload.Phase.INSTALLING -> t("正在校验、安装并重新部署…", "Verifying, installing and redeploying…", "検証・導入・再配備中…")
            WanxiangModelDownload.Phase.INSTALLED -> t("已安装 · 384 MB", "Installed · 384 MB", "導入済み・384 MB")
            WanxiangModelDownload.Phase.DELETING -> t("正在删除并恢复基础解码…", "Deleting and restoring base decoding…", "削除して基本デコードに復帰中…")
            WanxiangModelDownload.Phase.CANCELLED -> t("已取消 · 基础离线输入可用", "Cancelled · basic offline input available", "中止済み・基本オフライン入力は使用可能")
            WanxiangModelDownload.Phase.FAILED -> t("操作失败，可重试；基础离线输入不受影响", "Operation failed; retry available. Basic offline input is unaffected", "操作に失敗しました。再試行できます。基本オフライン入力には影響しません") + "\n${state.error.orEmpty()}"
        }
        progress.visibility = if (phase == WanxiangModelDownload.Phase.DOWNLOADING || busy) VISIBLE else GONE
        progress.isIndeterminate = busy
        progress.progress = (state.bytes * 1000 / WanxiangModelStore.SIZE).toInt()
        action.text = if (phase == WanxiangModelDownload.Phase.DOWNLOADING) t("取消下载", "Cancel download", "ダウンロードを中止")
            else if (phase == WanxiangModelDownload.Phase.FAILED || phase == WanxiangModelDownload.Phase.CANCELLED) t("重试下载", "Retry download", "再ダウンロード")
            else t("一键下载", "Download", "ダウンロード")
        action.visibility = if (phase == WanxiangModelDownload.Phase.INSTALLED) GONE else VISIBLE
        action.isEnabled = !busy
        delete.visibility = if (state.removable) VISIBLE else GONE
        delete.isEnabled = !busy && phase != WanxiangModelDownload.Phase.DOWNLOADING
    }
    override fun onAttachedToWindow() { super.onAttachedToWindow(); handler.post(update) }
    override fun onDetachedFromWindow() { handler.removeCallbacks(update); super.onDetachedFromWindow() }
}
