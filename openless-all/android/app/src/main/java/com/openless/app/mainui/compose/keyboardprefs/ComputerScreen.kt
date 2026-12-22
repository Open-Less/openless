package com.openless.app.mainui.compose.keyboardprefs

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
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
internal fun ComputerScreen(back: () -> Unit) {
    val app = LocalContext.current.applicationContext
    val zh = LocalConfiguration.current.locales[0].language == "zh"
    fun t(c: String, e: String) = if (zh) c else e
    val scope = rememberCoroutineScope()
    val tokens = OpenLessTheme.tokens
    val client = ImeComputerConnection
    val target by client.target.collectAsState()
    val connected = target != null
    val device = target?.address ?: client.lastEndpoint(app)
    var manual by remember { mutableStateOf(false) }
    var address by remember { mutableStateOf(device.orEmpty()) }
    // Do not put credentials, QR data or draft text in a saved instance state.
    var pin by remember { mutableStateOf("") }
    var fingerprint by remember { mutableStateOf("") }
    var draft by remember(target) { mutableStateOf("") }
    var message by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    fun request(success: String, sending: Boolean = false, work: () -> Result) {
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
                    Result.OK -> success.also { if (sending) draft = "" else pin = "" }
                    Result.INVALID_INPUT -> if (sending) t("请输入单行文字，最多 4096 字节", "Enter a single line, up to 4096 bytes")
                        else t("请核对地址、配对码和证书指纹", "Check the address, pairing code and fingerprint")
                    Result.AUTH_FAILED -> t("配对码无效，请在电脑上刷新后重试", "Refresh the pairing code on your computer")
                    Result.CERT_FAILED -> t("无法验证电脑身份，请重新扫码", "Unable to verify the computer. Scan again")
                    Result.UNSUPPORTED -> t("请在电脑端允许插入文字，或更新 OpenLess", "Allow text insertion or update OpenLess on the computer")
                    Result.CONNECTION_FAILED -> t("无法连接，请检查局域网和电脑端服务", "Check your network and the computer service")
                    Result.REJECTED -> t("电脑未接收，请在电脑上选中可编辑文本框", "Select an editable field on your computer")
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
    OpenLessLargeTitlePage(t("连接电脑", "Connect to computer"), Modifier.fillMaxSize(), navigationIcon = { OpenLessBackButton(back) }) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().imePadding(), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
            OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    BasicText(when {
                        connected -> t("已连接", "Connected")
                        device != null -> t("上次连接 · 需要重新配对", "Last computer · pair again")
                        else -> t("尚未连接", "Not connected")
                    }, style = tokens.typography.headline)
                    device?.let { note(it) }
                    note(if (connected) t("在电脑上选中输入框。只有点击发送才会传输下方文字。", "Focus a text field on your computer. Only text you send below is shared.")
                        else t("两台设备接入同一局域网，在电脑端打开远程输入，扫描配对二维码。", "On the same local network, open Remote Input on the computer and scan its pairing code."))
                }
            }
            if (busy) note(t("正在处理…", "Working…")) else if (message.isNotEmpty()) note(message)
            if (connected) {
                OpenLessTextField(draft, { draft = it }, Modifier.fillMaxWidth(), t("输入要发送的文字", "Text to send"), enabled = !busy, maxLength = 4096, textStyle = tokens.typography.body)
                action(t("发送到电脑", "Send to computer"), draft.isNotBlank() && draft.toByteArray().size <= 4096) {
                    val text = draft
                    val expected = target ?: return@action
                    request(t("电脑已确认上屏", "Computer confirmed insertion"), sending = true) { client.sendText(text, expected) }
                }
                action(t("断开连接", "Disconnect")) { request(t("已断开", "Disconnected")) { client.disconnect(); Result.OK } }
            } else {
                action(t("扫码配对", "Scan pairing code")) {
                    val unavailable = t("无法扫码，请使用手动配对", "Scanner unavailable. Pair manually instead")
                    runCatching {
                        GmsBarcodeScanning.getClient(app).startScan().addOnSuccessListener { barcode ->
                            val uri = barcode.rawValue.orEmpty()
                            request(t("配对成功", "Paired")) { client.connect(app, uri) }
                        }.addOnFailureListener { message = unavailable; manual = true }
                    }.onFailure { message = unavailable; manual = true }
                }
                action(if (manual) t("收起手动配对", "Hide manual pairing") else t("手动配对", "Pair manually")) { manual = !manual }
                if (manual) {
                    OpenLessTextField(address, { address = it }, Modifier.fillMaxWidth(), t("电脑地址与端口", "Computer address and port"), enabled = !busy, maxLength = 256, textStyle = tokens.typography.body)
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
                        request(t("配对成功", "Paired")) { client.connect(app, host, code, fp) }
                    }
                }
            }
        }
    }
}
