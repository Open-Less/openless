package com.openless.app

import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.TextView
import android.widget.Toast

/** This is a private keyboard document. The host field is not a source of text. */
internal class ImeComputerStrip(
    context: Context, private val colors: ImePalette, private val english: Boolean,
    private val idle: () -> Boolean, private val settings: () -> Unit, private val close: () -> Unit,
    val session: Session,
) : LinearLayout(context) {
    // Retain only within the current IME presentation, never persisted to disk.
    class Session(var target: ImeComputerConnection.Target?) {
        var manual = false
        var draft = ""
        var pending = 0
        var stopped = false
        var status = ""
        var renderer: java.lang.ref.WeakReference<ImeComputerStrip>? = null
    }
    private var target by session::target
    private var manual by session::manual
    private var draft by session::draft
    private var pending by session::pending
    private var stopped by session::stopped
    private var status by session::status
    private fun t(chinese: String, en: String) = if (english) en else chinese
    private fun dp(n: Int) = (n * resources.displayMetrics.density + .5f).toInt()
    private fun item(size: Float, onTap: (() -> Unit)? = null) = TextView(context).apply {
        textSize = size; gravity = Gravity.CENTER; setTextColor(colors.text)
        isSingleLine = true; ellipsize = TextUtils.TruncateAt.END
        if (onTap != null) { isFocusable = true; setOnClickListener { if (isAttachedToWindow) onTap() } }
    }
    private val device = item(14f) { choose() }
    private val mode = item(13f) {
        if (draft.isEmpty() && pending == 0 && idle()) {
            manual = !manual; status = ""; refresh()
        } else warn()
    }
    private val line = item(13f)
    private val send = item(14f) {
        if (target == null || stopped && !manual) settings()
        else if (stopped && pending == 0) {
            if (target === ImeComputerConnection.target.value) {
                stopped = false; status = ""; refresh()
            } else choose()
        }
        else if (manual && pending == 0 && draft.isNotBlank() && idle()) dispatch(draft)
        else warn()
    }
    private fun warn() = Toast.makeText(context, t("请先确认候选并处理当前草稿", "Finish the current draft first"), Toast.LENGTH_SHORT).show()
    init {
        session.renderer = java.lang.ref.WeakReference(this)
        orientation = VERTICAL
        setPadding(dp(10), 0, dp(4), 0)
        background = GradientDrawable().apply { cornerRadius = dp(18).toFloat(); setColor(this@ImeComputerStrip.colors.key) }
        val header = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        device.gravity = Gravity.START or Gravity.CENTER_VERTICAL
        device.tag = "ime-computer-title"
        header.addView(device, LayoutParams(0, -1, 1f))
        mode.tag = "ime-computer-mode"; mode.setTextColor(colors.accent)
        header.addView(mode, LayoutParams(dp(112), -1))
        header.addView(item(20f, close).apply { text = "×"; tag = "ime-computer-close"; contentDescription = t("关闭", "Close") }, LayoutParams(dp(38), -1))
        addView(header, LayoutParams(-1, 0, 1f))
        val row = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        line.gravity = Gravity.START or Gravity.CENTER_VERTICAL; line.tag = "ime-computer-status"
        line.ellipsize = TextUtils.TruncateAt.START
        row.addView(line, LayoutParams(0, -1, 1f))
        send.tag = "ime-computer-connect"; send.setTextColor(colors.accent)
        row.addView(send, LayoutParams(dp(88), -1))
        addView(row, LayoutParams(-1, 0, 1f))
        refresh()
    }
    private fun choose() {
        if (target == null) { settings(); return }
        // An uncertain delivery can only be resumed by explicit review. Selecting
        // a new device preserves the draft but never dispatches or retries it.
        val review = stopped && manual
        if (pending != 0 || (draft.isNotEmpty() && !review) || !idle()) { warn(); return }
        val peers = ImeComputerConnection.targets.value
        val popup = PopupMenu(context, device)
        peers.forEachIndexed { i, peer -> popup.menu.add(0, i + 1, i, peer.address) }
        popup.menu.add(0, 0, peers.size, t("连接其他电脑", "Add computer"))
        popup.setOnMenuItemClickListener {
            if (!isAttachedToWindow || !idle() || pending != 0 ||
                (draft.isNotEmpty() && !(review && stopped && manual))) return@setOnMenuItemClickListener true
            val peer = peers.getOrNull(it.itemId - 1)
            if (peer == null) settings() else if (ImeComputerConnection.select(peer)) {
                target = ImeComputerConnection.target.value; status = ""; stopped = false; refresh()
            }
            true
        }
        popup.show()
    }
    private fun refresh() {
        device.text = (target?.address ?: t("输入到电脑", "Input to computer")) + "  ▾"
        mode.text = if (manual) t("编辑后发送 ⇄", "Draft ⇄") else t("直输 ⇄", "Direct ⇄")
        mode.visibility = if (target == null || stopped) GONE else VISIBLE
        line.setTextColor(if (draft.isEmpty()) colors.secondaryText else colors.text)
        line.text = when {
            manual && draft.isNotEmpty() -> draft
            status.isNotEmpty() -> status
            target == null -> ImeComputerConnection.lastEndpoint(context) ?: t("配对后选择电脑", "Pair a computer")
            manual -> draft.ifEmpty { t("在此编辑，点击发送", "Type here, then send") }
            else -> t("选词后直接上屏", "Confirmed text goes to the computer")
        }
        send.visibility = if (manual || target == null || stopped) VISIBLE else GONE
        send.text = when {
            stopped && manual -> t("检查后编辑", "Review")
            target == null || stopped -> t("连接电脑", "Connect")
            else -> t("发送", "Send")
        }
        send.isEnabled = stopped || target == null || pending == 0 && draft.isNotBlank()
        send.alpha = if (send.isEnabled) 1f else .45f
    }
    fun deleteDraft() {
        if (manual && pending == 0 && draft.isNotEmpty()) {
            draft = draft.substring(0, draft.offsetByCodePoints(draft.length, -1)); status = ""; refresh()
        }
    }
    fun accept(value: String): Boolean {
        if (!isShown || stopped || target == null || ImeComputerConnection.target.value !== target) return false
        if (!manual) return dispatch(value)
        if (pending != 0 || (draft + value).toByteArray().size > 4096) return false
        draft += value; status = ""; refresh(); return true
    }
    private fun dispatch(value: String): Boolean {
        val selected = target ?: return false
        if (stopped || ImeComputerConnection.target.value !== selected) return false
        val queued = ImeComputerConnection.enqueueText(value, selected) { result ->
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                if (selected !== target) return@post
                pending--
                if (result == ImeComputerConnection.Result.OK) {
                    if (manual) draft = ""
                    if (!stopped) status = if (pending == 0) t("已上屏", "Inserted") else t("发送中…", "Sending…")
                } else {
                    stopped = true
                    status = if (result == ImeComputerConnection.Result.UNKNOWN) t("未确认，请检查电脑", "Check the computer") else t("未上屏，请检查连接和光标", "Check connection and caret")
                }
                session.renderer?.get()?.let { view ->
                    view.refresh()
                    if (manual && stopped && view.isShown) Toast.makeText(view.context, status, Toast.LENGTH_LONG).show()
                }
            }
        }
        if (queued) { pending++; status = t("发送中…", "Sending…") }
        else status = t("未发送，请检查连接或文字", "Not sent")
        refresh(); return queued
    }
}
