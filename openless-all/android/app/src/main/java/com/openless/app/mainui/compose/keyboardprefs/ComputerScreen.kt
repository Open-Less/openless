package com.openless.app.mainui.compose.keyboardprefs

import android.content.ClipData
import android.content.ClipboardManager
import android.view.ViewTreeObserver
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.findViewTreeLifecycleOwner
import java.util.concurrent.atomic.AtomicLong
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import com.openless.app.ImeComputerConnection
import com.openless.app.ImeComputerConnection.Result
import com.openless.app.mainui.compose.designsystem.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext

// One outstanding request across screen recreation. Never retry an unacknowledged insert.
private val computerRequest = Mutex()

@Composable
internal fun rememberComputerHistory(): ImeComputerConnection.History {
    val app = LocalContext.current.applicationContext
    var history by remember(app) { mutableStateOf(ImeComputerConnection.history(app)) }
    DisposableEffect(app) {
        val subscription = ImeComputerConnection.observeHistory(app) { history = it }
        onDispose { subscription.close() }
    }
    return history
}

@Composable
internal fun ComputerScreen(back: () -> Unit) {
    val app = LocalContext.current.applicationContext
    val zh = LocalConfiguration.current.locales[0].language == "zh"
    fun t(c: String, e: String) = if (zh) c else e
    val scope = rememberCoroutineScope()
    val tokens = OpenLessTheme.tokens
    val client = ImeComputerConnection
    val view = LocalView.current
    val visibilityEpoch = remember(view) { AtomicLong() }
    DisposableEffect(view) {
        val lifecycle = view.findViewTreeLifecycleOwner()?.lifecycle
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE) visibilityEpoch.incrementAndGet()
        }
        val tree = view.viewTreeObserver
        val focus = ViewTreeObserver.OnWindowFocusChangeListener { if (!it) visibilityEpoch.incrementAndGet() }
        lifecycle?.addObserver(observer)
        tree.addOnWindowFocusChangeListener(focus)
        onDispose {
            visibilityEpoch.incrementAndGet()
            lifecycle?.removeObserver(observer)
            if (tree.isAlive) tree.removeOnWindowFocusChangeListener(focus)
        }
    }
    val target by client.target.collectAsState()
    val devices by client.targets.collectAsState()
    val (last, saved) = rememberComputerHistory()
    val offline = saved.filter { address -> devices.none { it.address == address } }
    var adding by remember { mutableStateOf(false) }
    val pairing = devices.isEmpty() || adding
    var manual by remember { mutableStateOf(false) }
    var editedAddress by remember { mutableStateOf<String?>(null) }
    val address = editedAddress ?: if (devices.isEmpty()) last.orEmpty() else ""
    // Do not put credentials, QR data or draft text in a saved instance state.
    var pin by remember { mutableStateOf("") }
    var fingerprint by remember { mutableStateOf("") }
    var draft by remember(target) { mutableStateOf("") }
    var message by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    fun transfer(expected: ImeComputerConnection.Target, grant: ImeComputerConnection.Grant, push: Boolean) {
        val epoch = visibilityEpoch.get()
        fun visible() = view.isShown && view.hasWindowFocus() &&
            view.findViewTreeLifecycleOwner()?.lifecycle?.currentState == Lifecycle.State.RESUMED
        if (busy || !visible()) return
        scope.launch {
            if (!computerRequest.tryLock()) return@launch
            busy = true
            message = ""
            try {
                val manager = app.getSystemService(ClipboardManager::class.java) ?: return@launch
                val result = client.transferClipboard(expected, grant, push,
                    foreground = { visibilityEpoch.get() == epoch },
                    read = read@{
                        if (!visible()) return@read null
                        val clip = manager.primaryClip ?: return@read null
                        if (clip.itemCount != 1 || !clip.description.hasMimeType("text/plain") ||
                            clip.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE", false) == true) return@read null
                        val item = clip.getItemAt(0)
                        if (item.uri != null || item.intent != null || item.htmlText != null) return@read null
                        item.text?.toString()
                    },
                    write = { text ->
                        check(visible())
                        val clip = ClipData.newPlainText("OpenLess", text)
                        clip.description.extras = android.os.PersistableBundle().apply {
                            putBoolean("android.content.extra.IS_SENSITIVE", true)
                        }
                        manager.setPrimaryClip(clip)
                    })
                message = when (result) {
                    Result.OK -> if (push) t("已复制到电脑", "Copied to computer") else t("已复制到手机", "Copied to phone")
                    Result.INVALID_INPUT -> t("仅支持非敏感纯文本，最多 4096 字节", "Only non-sensitive plain text up to 4096 bytes is allowed")
                    Result.UNKNOWN -> t("传输未确认，请先检查目标剪贴板", "Not confirmed. Check the destination clipboard first")
                    else -> t("未传输，请检查电脑授权及剪贴板内容", "Not transferred. Check permission and clipboard contents")
                }
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                message = t("无法访问剪贴板", "Clipboard unavailable")
            } finally {
                busy = false
                computerRequest.unlock()
            }
        }
    }
    fun request(success: String, sending: Boolean = false, connecting: Boolean = false, work: () -> Result) {
        if (busy) return
        scope.launch {
            if (!computerRequest.tryLock()) {
                message = t("正在处理上一次操作，请稍后重试", "Another request is in progress")
                return@launch
            }
            busy = true
            message = ""
            try {
                val result = withContext(Dispatchers.IO) { work() }
                message = when (result) {
                    Result.HISTORY_UNAVAILABLE -> t("无法读取已保存的配对，请解锁后重试或重新扫码", "Unlock and retry, or scan the pairing code again")
                    Result.FORGET_FAILED -> t("未能确认删除配对记录，请重试", "Could not confirm removal. Try again")
                    Result.OK, Result.CONNECTED_UNSAVED -> (if (result == Result.OK) success else
                        t("已连接，但未能确认保存配对，下次可能需要重新扫码", "Connected, but saving was not confirmed. You may need to pair again")).also {
                        if (sending) draft = ""
                        if (connecting) {
                            pin = ""
                            fingerprint = ""
                            editedAddress = ""
                            manual = false
                            adding = false
                        }
                    }
                    Result.INVALID_INPUT -> if (sending) t("请输入单行文字，最多 4096 字节", "Enter a single line, up to 4096 bytes")
                        else t("请核对地址、配对码和证书指纹", "Check the address, pairing code and fingerprint")
                    Result.AUTH_FAILED -> t("配对未通过，请核对电脑当前配对码或重新扫码", "Check the current pairing code or scan again")
                    Result.LOCKED -> t("电脑已锁定配对，请查看电脑端提示", "Pairing locked. Check the computer")
                    Result.REVOKED -> t("电脑已撤销授权，请重新配对", "Access revoked. Pair again")
                    Result.CERT_FAILED -> t("无法验证电脑身份，请重新扫码", "Unable to verify the computer. Scan again")
                    Result.UNSUPPORTED -> t("请在电脑端允许插入文字，或更新 OpenLess", "Allow text insertion or update OpenLess on the computer")
                    Result.CONNECTION_FAILED -> t("无法连接，请检查局域网和电脑端服务", "Check your network and the computer service")
                    Result.TARGET_UNAVAILABLE -> t("请先点击电脑上的可编辑文本框，再手动发送", "Focus an editable field on the computer, then send again")
                    Result.TEXT_NOT_ALLOWED -> t("请检查电脑文字输入权限或结束录音，再手动发送", "Check text permission or stop recording, then send again")
                    Result.REJECTED -> t("电脑拒绝接收，请检查输入权限", "Check text input permission on the computer")
                    Result.UNKNOWN -> t("未收到确认，请先检查电脑，避免重复输入", "No confirmation. Check the computer before retrying")
                }
            } finally {
                busy = false
                computerRequest.unlock()
            }
        }
    }
    @Composable fun action(label: String, enabled: Boolean = true, click: () -> Unit) {
        OpenLessSemanticButton(label, OpenLessComponentState(enabled = enabled && !busy), Modifier.fillMaxWidth(), onClick = click)
    }
    @Composable fun note(value: String) {
        BasicText(value, style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary))
    }
    // Visual-only narrow-screen affordance: drop card inset on very narrow widths
    // so pair/draft text keeps usable line length. No logic (state/send/clipboard) change.
    val narrow = LocalConfiguration.current.screenWidthDp < 360
    @Composable fun card(content: @Composable ColumnScope.() -> Unit) {
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.fillMaxWidth().padding(if (narrow) 12.dp else 18.dp), verticalArrangement = Arrangement.spacedBy(12.dp), content = content)
        }
    }
    @Composable fun link(label: String, click: () -> Unit) {
        BasicText(label, Modifier.clickable(enabled = !busy, role = Role.Button, onClick = click)
            .heightIn(min = 48.dp).wrapContentHeight().padding(horizontal = 6.dp),
            style = tokens.typography.body.copy(color = if (busy) tokens.colors.disabledContent else tokens.colors.accent))
    }
    @Composable fun heading(label: String) {
        BasicText(label, style = tokens.typography.headline.copy(color = tokens.colors.contentPrimary))
    }
    // The title page owns the scroll state. Resize its viewport, not just the last card.
    OpenLessLargeTitlePage(t("连接电脑", "Connect to computer"), Modifier.fillMaxSize().imePadding(), navigationIcon = { OpenLessBackButton(back) }) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
            if (devices.isNotEmpty()) card {
                heading(t("我的电脑", "My computers"))
                if (target == null) note(t("选择一台电脑接收文字", "Select a computer to receive text"))
                devices.forEach { device ->
                    val active = device === target
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Row(Modifier.weight(1f).selectable(active, enabled = !busy, role = Role.RadioButton) {
                            message = if (client.select(device)) "" else t("电脑已断开，请重新配对", "Disconnected. Pair again")
                        }.heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            val ink = if (active) tokens.colors.accent else tokens.colors.contentSecondary
                            Canvas(Modifier.size(42.dp).background(if (active) tokens.colors.accentContainer else tokens.colors.surfaceMuted, CircleShape).padding(10.dp)) {
                                val stroke = 1.7.dp.toPx()
                                drawRoundRect(ink, Offset(stroke, stroke), Size(size.width - 2 * stroke, size.height * .62f), CornerRadius(2.dp.toPx()), style = Stroke(stroke))
                                drawLine(ink, Offset(center.x, size.height * .7f), Offset(center.x, size.height * .9f), stroke)
                                drawLine(ink, Offset(size.width * .27f, size.height * .9f), Offset(size.width * .73f, size.height * .9f), stroke)
                            }
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                BasicText(device.address, Modifier.weight(1f), style = tokens.typography.body.copy(color = tokens.colors.contentPrimary), maxLines = 2, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                                BasicText(if (active) t("当前接收", "Selected") else t("点按切换", "Tap to select"), style = tokens.typography.footnote.copy(color = ink))
                            }
                        }
                        link(t("断开", "Disconnect")) {
                            request(t("已断开", "Disconnected")) { client.disconnect(device); Result.OK }
                        }
                    }
                }
                Spacer(Modifier.fillMaxWidth().height(1.dp).background(tokens.colors.divider))
                link(if (adding) t("取消配对", "Cancel pairing") else t("连接其他电脑", "Connect another computer")) {
                    adding = !adding
                    manual = false
                    pin = ""
                    fingerprint = ""
                    editedAddress = ""
                    message = ""
                }
            }
            if (busy) note(t("正在处理…", "Working…")) else if (message.isNotEmpty()) note(message)
            if (offline.isNotEmpty()) card {
                heading(t("已保存的电脑", "Saved computers"))
                offline.forEach { endpoint ->
                    note(endpoint)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        link(t("重新连接", "Reconnect")) {
                            request(t("已重新连接", "Reconnected"), connecting = true) { client.reconnect(app, endpoint) }
                        }
                        link(t("忘记电脑", "Forget computer")) {
                            request(t("已忘记电脑", "Computer forgotten")) {
                                if (client.forget(app, endpoint)) Result.OK else Result.FORGET_FAILED
                            }
                        }
                    }
                }
            }
            if (pairing) card {
                heading(if (devices.isEmpty()) t("配对电脑", "Pair a computer") else t("连接其他电脑", "Connect another computer"))
                if (devices.isEmpty() && last != null && last !in saved) note(t("上次连接：$last，需重新配对", "Last used: $last. Pair again to reconnect."))
                note(t("配对成功后加密保存，可断开后忘记电脑。", "Pairings are saved encrypted. Disconnect to forget a computer."))
                note(t("手机和电脑接入同一局域网。在电脑端打开远程输入，扫描电脑上的二维码。", "Join the same local network. Open Remote Input on your computer and scan its QR code."))
                action(t("扫码配对", "Scan pairing code")) {
                    val unavailable = t("无法扫码，请使用手动配对", "Scanner unavailable. Pair manually instead")
                    runCatching {
                        GmsBarcodeScanning.getClient(app).startScan().addOnSuccessListener { barcode ->
                            val uri = barcode.rawValue.orEmpty()
                            request(t("配对成功", "Paired"), connecting = true) { client.connect(app, uri) }
                        }.addOnFailureListener { message = unavailable; manual = true }
                    }.onFailure { message = unavailable; manual = true }
                }
                link(if (manual) t("收起手动配对", "Hide manual pairing") else t("手动配对", "Pair manually")) { manual = !manual; pin = ""; fingerprint = "" }
                if (manual) {
                    OpenLessTextField(address, { editedAddress = it }, Modifier.fillMaxWidth(), t("电脑地址与端口", "Computer address and port"), enabled = !busy, maxLength = 256, textStyle = tokens.typography.body)
                    val pinLabel = t("配对码", "Pairing code")
                    OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
                        BasicTextField(pin, { pin = it.filter(Char::isDigit).take(6) },
                            Modifier.fillMaxWidth().padding(16.dp).semantics { contentDescription = pinLabel },
                            enabled = !busy, singleLine = true, visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                            cursorBrush = SolidColor(tokens.colors.contentPrimary), textStyle = tokens.typography.body,
                            decorationBox = { editor -> Box { if (pin.isEmpty()) note(pinLabel); editor() } })
                    }
                    OpenLessTextField(fingerprint, { fingerprint = it }, Modifier.fillMaxWidth(), t("电脑端 CA 指纹（SHA-256）", "CA fingerprint (SHA-256)"), enabled = !busy, maxLength = 128, textStyle = tokens.typography.body)
                    action(t("连接", "Connect"), address.isNotBlank() && pin.length == 6 && fingerprint.isNotBlank()) {
                        val host = address.trim(); val code = pin; val fp = fingerprint.trim()
                        request(t("配对成功", "Paired"), connecting = true) { client.connect(app, host, code, fp) }
                    }
                }
            }
            card {
                heading(t("应用内编辑发送", "Edit and send"))
                note(t("先在电脑上点选输入框。在这里编辑单行文字，点按发送后才会传到所选电脑。", "Focus a field on your computer. Edit a single line here, then tap Send to share it with the selected computer."))
                val expected = target
                if (expected != null) {
                    val tooLong = draft.toByteArray().size > 4096
                    OpenLessTextField(draft, { draft = it; message = "" }, Modifier.fillMaxWidth(), t("输入要发送的文字", "Text to send"), enabled = !busy, maxLength = 4096, textStyle = tokens.typography.body)
                    if (tooLong) note(t("文字超过 4096 字节，请分段发送", "Over 4096 bytes. Send in smaller parts."))
                    action(t("发送到电脑", "Send to computer"), draft.isNotBlank() && !tooLong) {
                        val text = draft
                        request(t("电脑已确认上屏", "Computer confirmed insertion"), sending = true) { client.sendText(text, expected) }
                    }
                }
            }
            target?.let { expected ->
                key(expected) {
                    val grant by expected.clipboard.permission.collectAsState()
                    card {
                        heading(t("传输剪贴板", "Transfer clipboard"))
                        val permission = grant
                        if (permission == null) {
                            note(t("请在电脑上为本次连接允许剪贴板传输。", "Allow clipboard transfers for this connection on your computer."))
                        } else {
                            note(t("仅在点按时传输纯文本，将覆盖目标剪贴板。请勿传输密码或验证码。", "Tap to replace the destination clipboard with plain text. Never share passwords or verification codes."))
                            action(t("发送手机剪贴板到电脑", "Copy phone clipboard to computer")) { transfer(expected, permission, true) }
                            action(t("接收电脑剪贴板到手机", "Copy computer clipboard to phone")) { transfer(expected, permission, false) }
                        }
                    }
                }
            }
            card {
                heading(t("键盘直输", "Direct keyboard input"))
                note(t("在电脑上点选输入框，再在手机的普通输入框唤起键盘，点按「输入到电脑」。默认「直输」只发送新确认的文字，不发送拼音草稿。也可切换到「编辑后发送」。", "Focus a field on your computer. In a non-sensitive field on your phone, open the keyboard and tap Type on computer. Direct input sends only newly committed text, not pinyin drafts. You can also choose Edit before sending."))
            }
        }
    }
}
