package com.openless.app

import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.TextView
import android.widget.Toast
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach

/** This is a private keyboard document. The host field is not a source of text. */
internal class ImeComputerStrip(
    context: Context, private val colors: ImePalette, private val english: Boolean,
    private val idle: () -> Boolean, private val settings: () -> Unit, private val close: () -> Unit,
    val session: Session,
    private val reconnectSaved: (Context, String, () -> Boolean, (ImeComputerConnection.Target) -> Unit) -> ImeComputerConnection.Result =
        { app, address, accept, selected -> ImeComputerConnection.reconnect(app, address, accept, selected) },
) : LinearLayout(context) {
    // Retain only within the current IME presentation, never persisted to disk.
    class Session(var target: ImeComputerConnection.Target?) {
        var manual = false
        var draft = ""
        var pending = 0
        var batch = ImeComputerConnection.InputBatch()
        var pendingBytes = 0
        var stopped = false
        var status = ""
        var renderer: java.lang.ref.WeakReference<ImeComputerStrip>? = null

        // Receipts arrive in queue order. A disconnect clears the global selection,
        // so match the original session target and batch, not the live connection.
        fun settle(selected: ImeComputerConnection.Target, sentBatch: ImeComputerConnection.InputBatch,
                   value: String, direct: Boolean, result: ImeComputerConnection.Result): Boolean {
            if (selected !== target || sentBatch !== batch || pending == 0) return false
            pending--
            pendingBytes -= value.toByteArray().size
            if (result == ImeComputerConnection.Result.OK) {
                if (!direct) draft = ""
            } else {
                stopped = true
                if (direct && value != "\n" && value != "\b") {
                    manual = true
                    draft += value
                }
            }
            return true
        }

        fun appendDraft(value: String): Boolean {
            if (!manual || stopped || pending != 0 || value.isEmpty() || value.length > 4096 - draft.length) return false
            val next = draft + value
            if (!ImeComputerConnection.validDraft(next)) return false
            draft = next
            return true
        }
    }
    private var target by session::target
    private var manual by session::manual
    private var draft by session::draft
    private var pending by session::pending
    private var stopped by session::stopped
    private var status by session::status
    internal var activateInput: () -> Boolean = { true }
    private fun activateSelected() {
        if (activateInput()) return
        target = null
        stopped = true
        status = t("已连接，请在普通输入框重新打开输入到电脑", "Connected. Reopen computer input in a text field")
        Toast.makeText(context, status, Toast.LENGTH_LONG).show()
    }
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
        if (target == null || stopped && !manual) choose()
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
        row.addView(line, LayoutParams(0, -1, 1f))
        send.tag = "ime-computer-connect"; send.setTextColor(colors.accent)
        row.addView(send, LayoutParams(dp(88), -1))
        addView(row, LayoutParams(-1, 0, 1f))
        refresh()
    }
    private var historySubscription: AutoCloseable? = null
    private var selectionJob: kotlinx.coroutines.Job? = null
    private var historyPopup: PopupMenu? = null
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        selectionJob = ImeComputerConnection.target.onEach { refresh() }
            .launchIn(CoroutineScope(Dispatchers.Main))
        historySubscription = ImeComputerConnection.observeHistory(context.applicationContext) {
            historyPopup?.dismiss()
            refresh()
        }
    }
    private fun choose() {
        // An uncertain delivery can only be resumed by explicit review. Selecting
        // a new device preserves the draft but never dispatches or retries it.
        val review = stopped && manual
        if (pending != 0 || (draft.isNotEmpty() && !review) || !idle()) { warn(); return }
        val peers = ImeComputerConnection.targets.value
        val offline = ImeComputerConnection.savedAddresses(context).filter { address -> peers.none { it.address == address } }
        if (peers.isEmpty() && offline.isEmpty()) { settings(); return }
        val popup = PopupMenu(context, device)
        peers.forEachIndexed { i, peer -> popup.menu.add(0, i + 1, i, peer.address) }
        offline.forEachIndexed { i, address ->
            popup.menu.add(0, peers.size + i + 1, peers.size + i, t("重连 · ", "Reconnect · ") + address)
        }
        popup.menu.add(0, 0, peers.size + offline.size, t("连接其他电脑", "Add computer"))
        popup.setOnMenuItemClickListener {
            if (!isAttachedToWindow || !idle() || pending != 0 ||
                (draft.isNotEmpty() && !(review && stopped && manual))) return@setOnMenuItemClickListener true
            val peer = peers.getOrNull(it.itemId - 1)
            val saved = offline.getOrNull(it.itemId - peers.size - 1)
            if (saved != null) {
                // A click can already be queued when another screen forgets this row.
                if (saved in ImeComputerConnection.savedAddresses(context)) reconnect(saved)
                else {
                    status = t("配对记录已移除，请重新配对", "Pairing removed. Pair again")
                    Toast.makeText(context, status, Toast.LENGTH_SHORT).show()
                    refresh()
                }
            } else if (peer == null) settings() else if (ImeComputerConnection.select(peer)) {
                target = ImeComputerConnection.target.value; status = ""; stopped = false
                activateSelected()
                refresh()
            }
            true
        }
        historyPopup?.dismiss()
        historyPopup = popup
        popup.setOnDismissListener { if (historyPopup === popup) historyPopup = null }
        popup.show()
    }
    private var reconnectActive: java.util.concurrent.atomic.AtomicBoolean? = null
    override fun onDetachedFromWindow() {
        selectionJob?.cancel()
        selectionJob = null
        historySubscription?.close()
        historySubscription = null
        historyPopup?.dismiss()
        historyPopup = null
        // Release the shared presentation immediately, not after a socket timeout.
        if (reconnectActive?.getAndSet(false) == true) {
            pending--
            status = ""
            session.renderer?.get()?.takeIf { it !== this }?.refresh()
        }
        reconnectActive = null
        super.onDetachedFromWindow()
    }
    private fun reconnect(address: String) {
        val active = java.util.concurrent.atomic.AtomicBoolean(true)
        reconnectActive = active
        val original = ImeComputerConnection.target.value
        val app = context.applicationContext
        pending++
        stopped = true
        status = t("正在重连…", "Reconnecting…")
        refresh()
        kotlin.concurrent.thread(name = "OpenLess-reconnect", isDaemon = true) {
            var lease: ImeComputerConnection.Target? = null
            val result = runCatching {
                reconnectSaved(app, address, {
                    active.get() && original === ImeComputerConnection.target.value
                }) { lease = it }
            }
                .getOrDefault(ImeComputerConnection.Result.CONNECTION_FAILED)
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                if (!active.getAndSet(false)) return@post
                reconnectActive = null
                pending--
                val view = session.renderer?.get()
                if (view == null || !view.isShown) {
                    status = ""
                    view?.refresh()
                    return@post
                }
                if (lease != null && lease === ImeComputerConnection.target.value && view.idle()) {
                    target = lease
                    manual = true // Never resume direct delivery or replay a draft on reconnect.
                    stopped = false
                    status = if (result == ImeComputerConnection.Result.CONNECTED_UNSAVED)
                        t("已连接，保存未确认", "Connected, save unconfirmed") else ""
                    view.activateSelected()
                } else {
                    status = when (result) {
                        ImeComputerConnection.Result.AUTH_FAILED -> t("配对未通过，请核对电脑当前配对码", "Check the current pairing code")
                        ImeComputerConnection.Result.LOCKED -> t("配对已锁定，请查看电脑端提示", "Pairing locked. Check the computer")
                        ImeComputerConnection.Result.REVOKED -> t("授权已撤销，请重新配对", "Access revoked. Pair again")
                        ImeComputerConnection.Result.CERT_FAILED -> t("无法验证电脑身份，请重新扫码", "Verify the computer by scanning again")
                        ImeComputerConnection.Result.HISTORY_UNAVAILABLE -> t("无法读取配对记录，请解锁后重试或重新扫码", "Unlock and retry or scan again")
                        ImeComputerConnection.Result.UNSUPPORTED -> t("请在电脑端允许插入文字", "Allow text insertion on the computer")
                        ImeComputerConnection.Result.CONNECTION_FAILED -> t("无法连接，请检查局域网和电脑端服务", "Check network and computer service")
                        else -> t("重连未完成，请检查网络或重新配对", "Check network or pair again")
                    }
                    Toast.makeText(app, status, Toast.LENGTH_SHORT).show()
                }
                view.refresh()
            }
        }
    }
    private fun refresh() {
        // A replacement at the same address is still a different selection.
        // Let outstanding receipts settle before offering a new destination.
        if (pending == 0 && !stopped && target != null && target !== ImeComputerConnection.target.value) {
            stopped = true
            status = t("连接已变化，请重新选择电脑", "Connection changed. Select a computer again")
        }
        device.text = (target?.address ?: t("输入到电脑", "Input to computer")) + "  ▾"
        mode.text = if (manual) t("编辑后发送 ⇄", "Draft ⇄") else t("直输 ⇄", "Direct ⇄")
        mode.visibility = if (target == null || stopped) GONE else VISIBLE
        line.setTextColor(if (draft.isEmpty()) colors.secondaryText else colors.text)
        line.ellipsize = if (!stopped && manual && draft.isNotEmpty()) TextUtils.TruncateAt.START else TextUtils.TruncateAt.END
        line.text = when {
            stopped && status.isNotEmpty() -> status
            manual && draft.isNotEmpty() -> draft
            status.isNotEmpty() -> status
            target == null -> ImeComputerConnection.lastEndpoint(context) ?: t("配对后选择电脑", "Pair a computer")
            manual -> draft.ifEmpty { t("在此编辑，点击发送", "Type here, then send") }
            else -> t("选词后直接上屏", "Confirmed text goes to the computer")
        }
        send.visibility = if (manual || target == null || stopped) VISIBLE else GONE
        send.text = when {
            stopped && manual && target != null && target === ImeComputerConnection.target.value -> t("检查后编辑", "Review")
            target == null || stopped -> t("连接电脑", "Connect")
            else -> t("发送", "Send")
        }
        // The connect/review entries stay tappable; a real send needs a live
        // connection, no in-flight delivery, an idle host draft, and text.
        // Descriptions are fixed reasons only — never the draft or address.
        val connected = target != null && ImeComputerConnection.isConnected() &&
            ImeComputerConnection.target.value === target
        val ready = idle()
        send.isEnabled = stopped || target == null ||
            (connected && pending == 0 && draft.isNotBlank() && ready)
        send.contentDescription = when {
            stopped && manual && connected -> t("检查后编辑", "Review")
            target == null || stopped -> t("连接电脑", "Connect computer")
            pending != 0 -> t("发送不可用，发送中", "Send unavailable — sending")
            !connected -> t("发送不可用，未连接电脑", "Send unavailable — not connected")
            !ready -> t("发送不可用，请先确认候选并处理当前草稿", "Finish the current draft first")
            draft.isBlank() -> t("发送不可用，请输入文字", "Send unavailable — enter text first")
            else -> t("发送", "Send")
        }
        send.alpha = if (send.isEnabled) 1f else .45f
        // Mode stays tappable so the existing guard can still explain itself;
        // only dim it and state the reason when a switch would be refused.
        val modeReady = draft.isEmpty() && pending == 0 && ready
        mode.alpha = if (modeReady) 1f else .45f
        mode.contentDescription = when {
            pending != 0 -> t("模式切换不可用，发送中", "Mode unavailable — sending")
            !ready -> t("模式切换不可用，请先确认候选并处理当前草稿", "Finish the current draft first")
            draft.isNotEmpty() -> t("模式切换不可用，请先发送当前草稿", "Send the current draft first")
            else -> mode.text.toString()
        }
    }
    /** Repaint from the session flags (host idle may have changed). */
    internal fun refreshState() = refresh()
    private var nextHintAt = 0L
    internal fun explainUnavailable() {
        val now = android.os.SystemClock.uptimeMillis()
        if (!isShown || now < nextHintAt) return
        nextHintAt = now + 2500L
        val hint = when {
            reconnectActive?.get() == true && pending > 0 && stopped ->
                t("正在重连，连接后请重新输入", "Reconnecting. Type again once connected")
            target == null && !stopped -> t("请先连接并选择电脑，再输入", "Connect and select a computer before typing")
            target == null && !ImeComputerConnection.isConnected() -> t("请先重新连接电脑，再输入", "Reconnect before typing")
            else -> t("输入会话已失效，请在普通输入框重新打开输入到电脑", "Reopen computer input in a text field")
        }
        Toast.makeText(context, hint, Toast.LENGTH_SHORT).show()
    }
    fun deleteDraft() {
        if (manual && pending == 0 && draft.isNotEmpty()) {
            draft = ImeGraphemeText.dropLastCluster(draft); status = ""; refresh()
        }
    }

    /** A lone Enter is not text and cannot be typed into a single-line draft.
     *  Standalone only: a non-empty manual draft is sent via [sendDraft]. */
    fun commitEnter(): Boolean {
        if (stopped || target == null || (manual && draft.isNotEmpty())) return false
        return dispatch("\n")
    }

    /** Standalone remote Backspace; the peer applies it to its own caret. */
    fun commitBackspace(): Boolean {
        if (stopped || target == null || (manual && draft.isNotEmpty())) return false
        return dispatch("\b")
    }

    /** Send the manual draft as one commit; the callback clears it on OK. */
    fun sendDraft(): Boolean {
        if (!manual || stopped || target == null || pending != 0 || draft.isBlank() || !idle()) return false
        return dispatch(draft)
    }
    fun accept(value: String): Boolean {
        if (!isShown || stopped || target == null) return false
        if (ImeComputerConnection.target.value !== target) { refresh(); return false }
        if (!manual) return dispatch(value)
        if (pending != 0) return false
        if (!session.appendDraft(value)) {
            Toast.makeText(context, t("仅支持单行文字，最多 4096 字节", "Single line only, up to 4096 bytes"), Toast.LENGTH_SHORT).show()
            return false
        }
        status = ""; refresh(); return true
    }
    private fun dispatch(value: String): Boolean {
        val selected = target ?: return false
        if (stopped || ImeComputerConnection.target.value !== selected) return false
        val direct = !manual
        val bytes = value.toByteArray().size
        if (bytes > 4096 - session.pendingBytes) {
            Toast.makeText(context, t("待确认文字过多，请稍后再输入", "Wait for pending text to finish"), Toast.LENGTH_SHORT).show()
            return false
        }
        if (pending == 0) session.batch = ImeComputerConnection.InputBatch()
        val sentBatch = session.batch
        val queued = sentBatch.enqueue(value, selected) { result ->
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                val firstFailure = !stopped
                if (!session.settle(selected, sentBatch, value, direct, result)) return@post
                if (result == ImeComputerConnection.Result.OK) {
                    if (!stopped) status = if (pending == 0) t("已上屏", "Inserted") else t("发送中…", "Sending…")
                } else {
                    if (result == ImeComputerConnection.Result.TARGET_UNAVAILABLE || result == ImeComputerConnection.Result.TEXT_NOT_ALLOWED) {
                        // A negative ACK is not a disconnect. Require review, never replay.
                        val control = value == "\n" || value == "\b"
                        status = when {
                            control && result == ImeComputerConnection.Result.TEXT_NOT_ALLOWED ->
                                t("电脑未接受特殊键：请更新电脑端或允许文字输入", "Computer rejected the special key: update the computer app or allow text input")
                            control ->
                                t("电脑未接受特殊键：请先点击电脑输入框", "Computer rejected the special key: focus a computer text field first")
                            result == ImeComputerConnection.Result.TEXT_NOT_ALLOWED ->
                                t("未上屏，请检查电脑文字输入权限或结束录音，再检查后发送", "Check text permission or stop recording, then review and send")
                            else -> t("未上屏，请先点击电脑输入框，再检查后发送", "Focus a computer text field, then review and send")
                        }
                    } else if (result == ImeComputerConnection.Result.UNKNOWN) {
                        // Removing this peer fails later queued items, but cannot prove
                        // that the in-flight write did not reach the editor.
                        status = t("未确认，请检查电脑", "Check the computer")
                    } else if (firstFailure) {
                        status = t("未上屏，请检查连接和光标", "Check connection and caret")
                    }
                }
                session.renderer?.get()?.let { view ->
                    view.refresh()
                    if (pending == 0 && manual && stopped && view.isShown) Toast.makeText(view.context, status, Toast.LENGTH_LONG).show()
                }
            }
        }
        if (queued) { pending++; session.pendingBytes += bytes; status = t("发送中…", "Sending…") }
        else status = t("未发送，请检查连接或文字", "Not sent")
        refresh(); return queued
    }
}
