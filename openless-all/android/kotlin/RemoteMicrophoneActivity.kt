package com.openless.app

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Bundle
import android.util.Base64
import android.widget.*
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import org.json.JSONObject
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean

/** Explicit foreground-only remote microphone. Never calls local dictation or ASR. */
open class RemoteMicrophoneActivity : Activity() {
    protected open fun invokeNative(args: String): String = OpenLessNative.nativeRemoteMicrophoneCall(args)
    private val worker = Executors.newSingleThreadExecutor()
    private val revoker = Executors.newSingleThreadExecutor()
    private val sending = AtomicBoolean(false)
    // Ordinary-stop gate: claimed before the native "stop" is queued on the
    // (serial) worker and released only in that queued task's finally, so a
    // restart cannot begin while a stop is still queued/running. Unbind never
    // claims it (see stopCapture): a later unbind is never swallowed by an
    // earlier ordinary stop and goes straight to the revoker.
    private val stopping = AtomicBoolean(false)
    private val heartbeat = Executors.newSingleThreadScheduledExecutor()
    @Volatile private var bound = false
    @Volatile private var alive = true
    @Volatile private var foreground = false
    @Volatile private var recorder: AudioRecord? = null
    private var epoch = 0L
    private lateinit var status: TextView
    private lateinit var endpoint: EditText
    private lateinit var code: EditText
    private var fingerprint: String? = null
    private fun call(args: JSONObject): JSONObject {
        val raw = try { invokeNative(args.toString()) } catch (_: LinkageError) {
            throw IllegalStateException("native remote microphone host unavailable")
        }
        val reply = JSONObject(raw)
        check(reply.optBoolean("ok")) { reply.optString("error", "远程麦克风失败") }
        return reply.getJSONObject("value")
    }
    private fun action(name: String) = JSONObject().put("action", name).put("epoch", epoch)
    private fun report(text: String) { runOnUiThread { if (alive) status.text = text } }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val layout = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(24, 32, 24, 24) }
        status = TextView(this).apply { text = "WAIT_PEER · 仅向已配对电脑发送16kHz单声道PCM；电脑识别并润色，手机不处理。离开页面立即停止并解绑。" }
        endpoint = EditText(this).apply { hint = "电脑 LAN IP:端口（默认8443）"; setSingleLine() }
        code = EditText(this).apply { hint = "六位配对码"; inputType = 18; setSingleLine() }
        layout.addView(status); layout.addView(endpoint); layout.addView(code)
        fun button(title: String, handler: () -> Unit) { layout.addView(Button(this).apply { text = title; setOnClickListener { handler() } }) }
        button("扫描电脑原生配对二维码") {
            GmsBarcodeScanning.getClient(this).startScan().addOnSuccessListener { barcode ->
                if (!alive) return@addOnSuccessListener
                try {
                    val pair = JSONObject(barcode.rawValue ?: "")
                    require(pair.has("cert_sha256") && pair.getString("cert_sha256").length == 64)
                    endpoint.setText(pair.getString("endpoint")); code.setText(pair.getString("pair_code"))
                    fingerprint = pair.getString("cert_sha256")
                    report("已读取二维码。点击配对将直接核验证书指纹。")
                } catch (_: Exception) { report("不是有效的 OpenLess 原生配对二维码") }
            }.addOnFailureListener { report("扫码系统服务不可用；可使用IP和配对码双向认证") }
        }
        button("手动模式（清除扫码指纹）") { fingerprint = null; report("手动模式：通过配对码双向认证，无需安装证书") }
        button("配对 / 连接") {
            val address = endpoint.text.toString().trim().let { if (':' in it) it else "$it:8443" }
            val request = JSONObject().put("action", "pair").put("endpoint", address).put("pair_code", code.text.toString())
            fingerprint?.let { request.put("cert_sha256", it) }
            worker.execute { try { epoch = call(request).getLong("epoch"); if (!foreground) { call(action("unbind")); return@execute }; bound = true; call(action("connect")); report("CONNECTED · 可开始采音") } catch (_: Exception) { report("配对失败：请核对电脑开关、地址、配对码及指纹；不会发送音频") } }
        }
        button("开始说话（只发送给电脑）") {
            if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 209); return@button
            }
            startCapture()
        }
        button("说完了 / 电脑上屏") { stopCapture(false) }
        button("断线重连（不自动恢复录音）") {
            // Stop OS input immediately. Cancel the remote UUID before opening a
            // fresh authenticated connection; only “说完了” may send normal stop.
            sending.set(false); runCatching { recorder?.stop() }
            worker.execute { try {
                epoch = call(action("disconnect")).getLong("epoch")
                epoch = call(action("connect")).getLong("epoch")
                report("CONNECTED · 请重新点击开始")
            } catch (_: Exception) { report("DISCONNECTED · 重连失败") } }
        }
        button("解绑并撤销本次采音凭据") { stopCapture(true) }
        setContentView(layout)
        heartbeat.scheduleWithFixedDelay({
            if (alive && bound && !sending.get()) worker.execute {
                if (!bound || sending.get()) return@execute
                try {
                    val state = call(JSONObject().put("action", "status")); epoch = state.getLong("epoch")
                    if (state.getString("state") == "DISCONNECTED") {
                        call(action("connect")); report("CONNECTED · 已重连，请重新点击开始")
                    } else call(action("heartbeat"))
                } catch (_: Exception) { report("DISCONNECTED · 自动重连不会恢复录音") }
            }
        }, 5, 5, java.util.concurrent.TimeUnit.SECONDS)
    }
    private fun startCapture() {
        if (stopping.get()) return // a previous ordinary stop has not completed yet
        if (!sending.compareAndSet(false, true)) return
        try { worker.execute {
            var audio: AudioRecord? = null
            try {
                if (!alive || !foreground || !sending.get() || stopping.get()) return@execute
                call(action("start"))
                if (!alive || !foreground || !sending.get() || stopping.get()) return@execute
                val minimum = AudioRecord.getMinBufferSize(16000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
                check(minimum > 0)
                audio = AudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION, 16000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(6400, minimum))
                check(audio.state == AudioRecord.STATE_INITIALIZED)
                recorder = audio
                if (!alive || !foreground || !sending.get() || stopping.get()) return@execute
                audio.startRecording(); report("CONNECTED · 正在向电脑发送麦克风")
                val buffer = ByteArray(1280)
                while (sending.get() && alive) {
                    val count = audio.read(buffer, 0, buffer.size)
                    if (!sending.get() || !alive) break
                    check(count > 0 && count % 2 == 0)
                    call(action("pcm").put("pcm", Base64.encodeToString(buffer, 0, count, Base64.NO_WRAP)))
                }
            } catch (_: Exception) {
                if (bound && alive) {
                    val disconnected = runCatching { call(JSONObject().put("action", "status")).optString("state") == "DISCONNECTED" }.getOrDefault(true)
                    if (disconnected) report("DISCONNECTED · 已停止采音，重连不自动恢复录音")
                    else {
                        bound = false
                        revoker.execute { runCatching { call(JSONObject().put("action", "unbind")) } }
                        report("UNBOUND · 麦克风不可用，已取消电脑会话；请重新配对")
                    }
                }
            }
            finally { sending.set(false); recorder = null; runCatching { audio?.stop() }; audio?.release() }
        } } catch (_: RejectedExecutionException) { sending.set(false) }
    }
    /** Stop the OS recorder immediately, BEFORE waiting behind any network work. */
    private fun stopCapture(unbind: Boolean) {
        if (unbind) bound = false
        // Revoke sending BEFORE recorder.stop(), and (ordinary stop only)
        // close the stopping gate BEFORE queueing the native stop.
        sending.set(false)
        // Unbind is independent: it never claims, waits on, or is deduped by
        // the ordinary-stop gate, so it always reaches the revoker at once.
        val claimed = !unbind && stopping.compareAndSet(false, true)
        runCatching { recorder?.stop() }
        if (unbind) {
            try {
                revoker.execute {
                    try { call(action("unbind")); report("UNBOUND · 录音、连接和内存凭据已撤销") }
                    catch (_: Exception) { report("解绑失败，请重试") }
                    finally { bound = false }
                }
            } catch (_: RejectedExecutionException) { bound = false }
        } else if (claimed) {
            // Duplicate ordinary stops while one is in flight claim nothing
            // and queue nothing. The single queued stop runs on the serial
            // worker after capture has ended (worker guarantee) and releases
            // the gate in finally, even if the native stop throws.
            try {
                worker.execute {
                    try { call(action("stop")); report("CONNECTED · 电脑正在识别并上屏") }
                    catch (_: Exception) { report("已停止本机采音") }
                    finally { stopping.set(false) }
                }
            } catch (_: RejectedExecutionException) { stopping.set(false) }
        }
        if (unbind) { code.text.clear(); fingerprint = null }
    }
    override fun onResume() { super.onResume(); foreground = true }
    override fun onPause() { foreground = false; super.onPause(); stopCapture(true) }
    override fun onDestroy() { alive = false; heartbeat.shutdownNow(); stopCapture(true); worker.shutdown(); revoker.shutdown(); super.onDestroy() }
}
