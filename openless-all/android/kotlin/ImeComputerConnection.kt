package com.openless.app

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.URI
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Base64
import java.util.UUID
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.CompletableFuture
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLHandshakeException
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

/** Process-local LAN sessions. Call connect/sendText/disconnect off the UI thread.
 * No retry after a write: losing the ACK does not mean the insertion failed. */
object ImeComputerConnection {
    enum class Result { OK, CONNECTED_UNSAVED, FORGET_FAILED, HISTORY_UNAVAILABLE, INVALID_INPUT, CONNECTION_FAILED, AUTH_FAILED, LOCKED, REVOKED, CERT_FAILED, UNSUPPORTED, TARGET_UNAVAILABLE, TEXT_NOT_ALLOWED, REJECTED, UNKNOWN }

    internal class Target(val address: String, val clipboard: ClipboardChannel = ClipboardChannel())
    internal interface Peer {
        val address: String
        val clipboard: ClipboardChannel
        fun commit(text: String, stillSelected: () -> Boolean): Result
        fun close()
    }

    // A target is a selection lease, not just an address. Even A -> B -> A must
    // invalidate pending work captured during the first selection of A.
    internal class Router {
        private class Link(val peer: Peer) {
            var target = Target(peer.address, peer.clipboard)
            val worker = ThreadPoolExecutor(0, 1, 30, TimeUnit.SECONDS, ArrayBlockingQueue(64),
                java.util.concurrent.ThreadFactory { task -> Thread(task, "OpenLess-commit").apply { isDaemon = true } })
        }
        private val links = mutableMapOf<String, Link>()
        private val current = kotlinx.coroutines.flow.MutableStateFlow<Target?>(null)
        private val devices = kotlinx.coroutines.flow.MutableStateFlow<List<Target>>(emptyList())
        val target: kotlinx.coroutines.flow.StateFlow<Target?> get() = current
        val targets: kotlinx.coroutines.flow.StateFlow<List<Target>> get() = devices

        fun attach(peer: Peer, accept: () -> Boolean = { true }): Boolean {
            val previous = synchronized(this) {
                if (!accept()) return false
                val link = Link(peer)
                val old = links.put(peer.address, link)
                select(link.target)
                old
            }
            previous?.worker?.shutdown()
            previous?.peer?.close()
            return true
        }

        @Synchronized fun select(device: Target): Boolean {
            val link = links[device.address] ?: return false
            if (device !== link.target) return false
            if (current.value === device) return true
            link.target = Target(device.address, link.peer.clipboard)
            current.value = link.target
            devices.value = links.values.map { it.target }
            return true
        }

        fun disconnect(device: Target) {
            val peer = synchronized(this) { links[device.address]?.takeIf { it.target === device }?.peer }
            if (peer != null) remove(peer, device)
        }

        fun remove(peer: Peer, expected: Target? = null) {
            synchronized(this) {
                val link = links[peer.address] ?: return
                if (link.peer !== peer || (expected != null && link.target !== expected)) return
                links.remove(peer.address)
                current.compareAndSet(link.target, null)
                devices.value = links.values.map { it.target }
                link.worker.shutdown() // drain stale callbacks, never replay their text
            }
            peer.close()
        }

        fun enqueue(text: String, expected: Target?, done: (Result) -> Unit) = enqueueBatch(text, expected, null, done)

        @Synchronized fun enqueueBatch(text: String, expected: Target?, batch: InputBatch?, done: (Result) -> Unit): Boolean {
            if (expected == null || expected !== current.value || !validText(text)) return false
            val link = links[expected.address] ?: return false
            if (link.target !== expected) return false
            try {
                link.worker.execute {
                    val result = try {
                        batch?.refusal ?: if (current.value !== expected) Result.CONNECTION_FAILED
                            else link.peer.commit(text) { current.value === expected }
                    } catch (_: Exception) { Result.UNKNOWN }
                    if (result == Result.TARGET_UNAVAILABLE || result == Result.TEXT_NOT_ALLOWED) batch?.refusal = result
                    if (result == Result.UNKNOWN) remove(link.peer)
                    done(result)
                }
            } catch (_: RejectedExecutionException) { return false }
            return true
        }
    }

    // One strip's outstanding commits, processed serially before UI callbacks run.
    internal class InputBatch {
        @Volatile var refusal: Result? = null
        fun enqueue(text: String, target: Target, done: (Result) -> Unit) = router.enqueueBatch(text, target, this, done)
    }
    private val router = Router()
    internal val target get() = router.target
    internal val targets get() = router.targets
    internal fun select(device: Target) = router.select(device)
    internal fun disconnect(device: Target) = router.disconnect(device)
    private fun prefs(context: Context) = context.getSharedPreferences("ime_computer", Context.MODE_PRIVATE)
    fun lastEndpoint(context: Context): String? = prefs(context).getString("address", null)
    private const val SAVED = "paired.v1:"
    private val pairingVault by lazy { AndroidKeystoreCredentialVault("openless.ime.computer.v1") }
    internal fun savedAddresses(context: Context): List<String> = prefs(context).all.keys
        .filter { it.startsWith(SAVED) }.map { it.removePrefix(SAVED) }.sorted()

    internal data class History(val last: String?, val saved: List<String>)
    internal fun history(context: Context) = History(lastEndpoint(context), savedAddresses(context))

    // SharedPreferences holds listeners weakly. Keep this subscription until the UI detaches.
    internal fun observeHistory(context: Context, changed: (History) -> Unit): AutoCloseable {
        val store = prefs(context)
        // Registration, disposal and preference callbacks all run on the UI thread.
        // Unregistering alone cannot cancel notifications already posted by a worker.
        var active = true
        val listener = android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (active && (key == null || key == "address" || key.startsWith(SAVED))) changed(history(context))
        }
        store.registerOnSharedPreferenceChangeListener(listener)
        changed(history(context)) // also cover changes between composition and registration
        return AutoCloseable {
            active = false
            store.unregisterOnSharedPreferenceChangeListener(listener)
        }
    }

    // Only an authenticated peer may update its record. Bind each encrypted
    // packet to the displayed endpoint and keep alternate interfaces inside it.
    internal fun pairingRecord(address: String, pair: Pairing): String =
        "openless-remote://$address?pin=${pair.pin}&fp=${pair.fingerprint}&ips=${pair.hosts.joinToString(",")}"

    internal fun rememberPair(context: Context, address: String, pair: Pairing, previous: String?,
        seal: (ByteArray, ByteArray) -> ByteArray = pairingVault::seal): Boolean {
        // A reconnect to the same endpoint already used its persisted record.
        if (previous == address) return prefs(context).edit().putString("address", address).commit()
        val key = SAVED + address
        val plain = pairingRecord(address, pair).toByteArray()
        try {
            val packet = seal(plain, key.toByteArray())
            if (packet.firstOrNull() != CREDENTIAL_STATUS_OK) return false
            val encoded = android.util.Base64.encodeToString(packet, 1, packet.size - 1, android.util.Base64.NO_WRAP)
            val edit = prefs(context).edit().putString(key, encoded).putString("address", address)
            if (previous != null) edit.remove(SAVED + previous)
            return edit.commit()
        } finally { plain.fill(0) }
    }

    internal fun readPair(context: Context, address: String,
        unseal: (ByteArray, ByteArray) -> ByteArray = pairingVault::open): Pairing? = runCatching {
        val key = SAVED + address
        val encoded = prefs(context).getString(key, null) ?: return null
        val plain = unseal(android.util.Base64.decode(encoded, android.util.Base64.NO_WRAP), key.toByteArray())
        try {
            if (plain.firstOrNull() != CREDENTIAL_STATUS_OK) return null
            parse(String(plain, 1, plain.size - 1, Charsets.UTF_8))
        } finally { plain.fill(0) }
    }.getOrNull()

    @Synchronized internal fun reconnect(context: Context, address: String,
        accept: () -> Boolean = { true }, selected: (Target) -> Unit = {}): Result {
        val pair = readPair(context, address) ?: return Result.HISTORY_UNAVAILABLE
        return connect(context, pair, address, accept, selected)
    }

    @Synchronized internal fun forget(context: Context, address: String): Boolean {
        val edit = prefs(context).edit().remove(SAVED + address)
        if (lastEndpoint(context) == address) edit.remove("address")
        return edit.commit()
    }
    fun endpoint(): String? = target.value?.address
    fun isConnected() = endpoint() != null

    fun disconnect() { target.value?.let { disconnect(it) } }

    fun connect(context: Context, uri: String): Result = connect(context, parse(uri))
    fun connect(context: Context, address: String, pin: String, fingerprint: String): Result =
        connect(context, manual(address, pin, fingerprint))

    // Android may report an unreachable interface as a plain SocketException.
    // Only wrap TCP connect: TLS, authentication and writes must never be retried here.
    internal fun tryTcp(connectSocket: () -> Unit): Boolean = try {
        connectSocket()
        true
    } catch (_: java.net.SocketException) {
        false
    } catch (_: java.net.SocketTimeoutException) {
        false
    }

    // Recheck ownership after every blocking stage, especially before sending hello.
    internal fun handshakeWhileSelected(accept: () -> Boolean, tls: () -> Unit,
        upgrade: () -> Unit, hello: () -> Unit, receive: () -> JSONObject): JSONObject? {
        if (!accept()) return null
        tls()
        if (!accept()) return null
        upgrade()
        if (!accept()) return null
        hello()
        if (!accept()) return null
        return receive()
    }

    @Synchronized private fun connect(context: Context, pair: Pairing?, previous: String? = null,
        accept: () -> Boolean = { true }, selected: (Target) -> Unit = {}): Result {
        if (pair == null) return Result.INVALID_INPUT
        // Keep the old four-by-three-second TCP budget, but share it among
        // all advertised interfaces instead of silently dropping the fifth.
        val started = System.nanoTime()
        for ((index, host) in pair.hosts.withIndex()) {
            if (!accept()) return Result.CONNECTION_FAILED
            val address = if (':' in host) "[$host]:${pair.port}" else "$host:${pair.port}"
            var candidate: Session? = null
            try {
                val tls = SSLContext.getInstance("TLS").apply {
                    init(null, arrayOf(PinnedCA(pair.fingerprint, host)), null)
                }
                val socket = tls.socketFactory.createSocket() as SSLSocket
                val session = Session(address, socket)
                candidate = session
                socket.enabledProtocols = socket.supportedProtocols.filter { it == "TLSv1.2" || it == "TLSv1.3" }.toTypedArray()
                socket.soTimeout = 6000
                val remainingMs = 12_000L - (System.nanoTime() - started) / 1_000_000L
                if (remainingMs <= 0) return Result.CONNECTION_FAILED
                val timeout = (remainingMs / (pair.hosts.size - index)).coerceIn(1L, 3000L)
                if (!tryTcp { socket.connect(InetSocketAddress(host, pair.port), timeout.toInt()) }) continue
                val reply = handshakeWhileSelected(accept, socket::startHandshake, session::open, {
                    session.send(JSONObject().put("type", "hello").put("deviceName", "OpenLess Android")
                        .put("pin", pair.pin).put("commit_text", true).put("clipboard_text_v1", true))
                }, session::nextMessage) ?: return Result.CONNECTION_FAILED
                val result = auth(reply)
                if (result != Result.OK) return result
                session.clipboard.negotiate(reply)
                socket.soTimeout = 75000 // server sends a WebSocket ping every 30s
                if (!router.attach(session, accept)) return Result.CONNECTION_FAILED
                candidate = null
                session.listen()
                val saved = runCatching { rememberPair(context, address, pair, previous) }.getOrDefault(false)
                target.value?.takeIf { it.clipboard === session.clipboard }?.let(selected)
                return if (saved) Result.OK else Result.CONNECTED_UNSAVED
            } catch (_: SSLHandshakeException) {
                return Result.CERT_FAILED
            } catch (_: Exception) {
                return Result.CONNECTION_FAILED
            } finally {
                candidate?.close()
            }
        }
        return Result.CONNECTION_FAILED
    }

    /** Capture expected before accepting a commit. True means queued, not acknowledged.
     * The callback runs on this peer's sender thread; never block it with sendText. */
    internal fun enqueueText(text: String, expected: Target?, onResult: (Result) -> Unit = {}) =
        router.enqueue(text, expected, onResult)

    internal fun sendText(text: String, expected: Target? = target.value): Result {
        if (!validText(text)) return Result.INVALID_INPUT
        val reply = CompletableFuture<Result>()
        if (!enqueueText(text, expected) { reply.complete(it) }) return Result.CONNECTION_FAILED
        return reply.join()
    }

    // A lone Enter (U+000A) or Backspace (U+0008) is a real commit the peer can
    // apply, never draft text. Embedded or other control-only text stays rejected.
    internal fun validText(text: String) =
        (text == "\n" || text == "\b" || validDraft(text)) &&
            (text == " " || text == "\n" || text == "\b" || text.isNotBlank())

    // While editing, a run of spaces may still become a nonblank single line.
    // A manual draft stays single-line: Enter is sent as its own commit and
    // never embedded into the draft, so newline remains invalid in drafts.
    internal fun validDraft(text: String) = text.length in 1..4096 &&
        text.none { it.isISOControl() || it == '\u2028' || it == '\u2029' } &&
        text.toByteArray().size <= 4096 && Charsets.UTF_8.newEncoder().canEncode(text)

    internal enum class SpecialKeyRoute { CONSUME_PINYIN, CONSUME_DRAFT, REMOTE_BACKSPACE, REMOTE_ENTER }

    /** Backspace priority: local pinyin first, then the local manual draft,
     *  and only when both are empty a standalone remote Backspace (U+0008). */
    internal fun backspaceRoute(hasPinyin: Boolean, hasDraft: Boolean) = when {
        hasPinyin -> SpecialKeyRoute.CONSUME_PINYIN
        hasDraft -> SpecialKeyRoute.CONSUME_DRAFT
        else -> SpecialKeyRoute.REMOTE_BACKSPACE
    }

    /** Enter priority: local pinyin first, then the local manual draft, and
     *  only when both are empty a standalone remote Enter (U+000A). */
    internal fun enterRoute(hasPinyin: Boolean, hasDraft: Boolean) = when {
        hasPinyin -> SpecialKeyRoute.CONSUME_PINYIN
        hasDraft -> SpecialKeyRoute.CONSUME_DRAFT
        else -> SpecialKeyRoute.REMOTE_ENTER
    }

    private val sensitive = Regex("密码|验证码|校验码|动态码|口令|密钥|配对码|password|passcode|passwd|otp|token|secret|private[ _-]?key|bearer|api[ _-]?key|verification[ _-]?code|\\bpin\\b", RegexOption.IGNORE_CASE)
    private val digits = Regex("\\p{Nd}{4}")
    internal fun safeClipboard(text: String): Boolean {
        if (text.length !in 1..4096 || text.isBlank() || text.toByteArray().size > 4096 ||
            !Charsets.UTF_8.newEncoder().canEncode(text) || text.any {
                (it.isISOControl() && it !in "\n\r\t") || it.category == CharCategory.FORMAT
            }) return false
        val normalized = java.text.Normalizer.normalize(text, java.text.Normalizer.Form.NFKC)
        if (sensitive.containsMatchIn(normalized) || digits.containsMatchIn(normalized.filterNot { it.isWhitespace() || it == '-' })) return false
        val word = normalized.trim()
        return word.any(Char::isWhitespace) || word.none { it in 'a'..'z' || it in 'A'..'Z' } || word.all(Char::isLetter)
    }

    // A grant belongs to one authenticated socket. Revocation invalidates even a
    // pending pull, including when the desktop grants permission again immediately.
    internal class Grant(val value: String)
    internal class ClipboardChannel(private val send: (JSONObject) -> Unit = {}) {
        private val granted = MutableStateFlow<Grant?>(null)
        val permission: StateFlow<Grant?> get() = granted
        private var supported = false
        private var sequence = 0L
        private var pending: CompletableFuture<JSONObject>? = null

        fun negotiate(reply: JSONObject) { supported = auth(reply) == Result.OK && reply.opt("clipboard_text_v1") == true }

        @Synchronized fun receive(message: JSONObject) {
            when (message.opt("type")) {
                "clipboard_permission" -> {
                    val value = message.opt("grant") as? String
                    if (!supported || message.opt("enabled") != true || value.isNullOrBlank() || value.length > 256) {
                        revoke()
                    } else if (granted.value?.value != value) {
                        revoke()
                        granted.value = Grant(value)
                    }
                }
                "clipboard_ack" -> if (message.opt("id") == sequence.toString()) pending?.complete(message)
            }
        }

        @Synchronized fun revoke() {
            granted.value = null
            pending?.complete(JSONObject())
        }

        fun exchange(text: String?, grant: Grant, active: () -> Boolean): JSONObject? {
            val reply = CompletableFuture<JSONObject>()
            try {
                synchronized(this) {
                    if (pending != null || permission.value !== grant || !active()) return null
                    pending = reply
                    val message = JSONObject().put("type", if (text == null) "clipboard_pull" else "clipboard_push")
                        .put("id", (++sequence).toString()).put("grant", grant.value).put("sensitive", false)
                    if (text != null) message.put("text", text)
                    send(message)
                }
                return reply.get(10, TimeUnit.SECONDS)
            } catch (_: Exception) { return null }
            finally { synchronized(this) { if (pending === reply) pending = null } }
        }
    }

    /** Only call from an explicit foreground button click. Clipboard access stays
     * on the caller's UI dispatcher; only the bounded network exchange moves to IO. */
    internal suspend fun transferClipboard(
        expected: Target, grant: Grant, push: Boolean, foreground: () -> Boolean,
        read: () -> String?, write: (String) -> Unit, source: Router = router,
    ): Result {
        fun active() = foreground() && source.target.value === expected && expected.clipboard.permission.value === grant
        if (!active()) return Result.REJECTED
        val text = if (push) read()?.takeIf(::safeClipboard) ?: return Result.INVALID_INPUT else null
        val reply = withContext(Dispatchers.IO) { expected.clipboard.exchange(text, grant, ::active) }
        if (!active() || reply == null) return Result.UNKNOWN
        if (reply.opt("ok") != true || (reply.has("sensitive") && reply.opt("sensitive") != false)) return Result.REJECTED
        if (!push) {
            val value = (reply.opt("text") as? String)?.takeIf(::safeClipboard) ?: return Result.INVALID_INPUT
            if (!active()) return Result.REJECTED
            write(value)
        }
        return Result.OK
    }

    internal fun auth(reply: JSONObject) = when {
        reply.opt("type") != "auth" -> Result.CONNECTION_FAILED
        reply.opt("ok") != true -> when (reply.opt("reason")) {
            "locked" -> Result.LOCKED
            "revoked" -> Result.REVOKED
            else -> Result.AUTH_FAILED
        }
        reply.opt("commit_text") != true -> Result.UNSUPPORTED
        else -> Result.OK
    }

    internal fun ack(reply: JSONObject?, id: String): Result {
        if (reply == null || reply.opt("type") != "commit_text_ack" || reply.opt("id") != id) return Result.UNKNOWN
        return when (reply.opt("ok")) {
            true -> Result.OK
            false -> when (reply.opt("reason")) {
                "outcome-unknown", "duplicate" -> Result.UNKNOWN
                "target-unavailable" -> Result.TARGET_UNAVAILABLE
                "not-authorized" -> Result.TEXT_NOT_ALLOWED
                else -> Result.REJECTED
            }
            else -> Result.UNKNOWN
        }
    }

    // Intentionally not a data class: toString must never contain the PIN.
    internal class Pairing(val hosts: List<String>, val port: Int, val pin: String, val fingerprint: String)

    internal fun parse(raw: String): Pairing? = runCatching {
        require(raw.length <= 4096 && raw.startsWith("openless-remote://") && '#' !in raw)
        val fields = mutableMapOf<String, String>()
        raw.substringAfter('?').split('&').forEach {
            val key = it.substringBefore('=')
            require(key in setOf("pin", "fp", "ips", "mdns") && '=' in it)
            require(fields.put(key, it.substringAfter('=')) == null)
        }
        val primary = manual(raw.removePrefix("openless-remote://").substringBefore('?'),
            fields.getValue("pin"), fields.getValue("fp")) ?: return null
        val extra = fields["ips"].orEmpty().split(',').filter(::literalIp)
        // Keep the explicit primary, even on a dual-stack desktop. Prefer
        // IPv4 only among alternatives, preserving the desktop's order.
        val hosts = (primary.hosts + extra.sortedBy { ':' in it }).distinct().take(16)
        Pairing(hosts, primary.port, primary.pin, primary.fingerprint)
    }.getOrNull()

    internal fun manual(address: String, pin: String, fingerprint: String): Pairing? = runCatching {
        val clean = address.trim().removePrefix("https://").removeSuffix("/")
        require(clean.length in 1..128 && clean.none { it in "/?#@%" } && !clean.endsWith(':'))
        val uri = URI("https://$clean")
        val host = uri.host.removeSurrounding("[", "]")
        val port = if (uri.port == -1) 8443 else uri.port
        val fp = fingerprint.replace(" ", "").replace(":", "").lowercase()
        require(literalIp(host) && port in 1..65535 && pin.matches(Regex("[0-9]{6}")))
        require(fp.matches(Regex("[0-9a-f]{64}")))
        Pairing(listOf(host), port, pin, fp)
    }.getOrNull()

    // Numeric LAN destinations only; do not pass arbitrary QR strings to DNS or preferences.
    private fun literalIp(host: String): Boolean {
        if (':' in host) return host.matches(Regex("[0-9a-fA-F:]{2,39}")) &&
            runCatching { InetAddress.getByName(host).address.size == 16 }.getOrDefault(false)
        val parts = host.split('.')
        return parts.size == 4 && parts.all { it.toIntOrNull()?.let { n -> n in 0..255 && n.toString() == it } == true }
    }

    /** The QR pin identifies the desktop's private CA, not its renewable leaf.
     * Use only that CA as a trust anchor, then require a matching IP SAN. */
    private class PinnedCA(private val fp: String, private val host: String) : X509TrustManager {
        override fun getAcceptedIssuers() = emptyArray<X509Certificate>()
        override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) = throw CertificateException()
        override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
            if (chain.size != 2) throw CertificateException()
            val (leaf, ca) = chain
            val hash = MessageDigest.getInstance("SHA-256").digest(ca.encoded).joinToString("") { "%02x".format(it) }
            if (hash != fp || ca.basicConstraints < 0 || leaf.basicConstraints >= 0) throw CertificateException()
            ca.checkValidity()
            leaf.checkValidity()
            val store = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
                load(null, null)
                setCertificateEntry("desktop", ca)
            }
            val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            factory.init(store)
            factory.trustManagers.filterIsInstance<X509TrustManager>().single().checkServerTrusted(chain, authType)
            val ip = InetAddress.getByName(host)
            if (leaf.subjectAlternativeNames?.any { entry ->
                    val name = entry.getOrNull(1) as? String
                    entry.firstOrNull() == 7 && name != null && literalIp(name) && InetAddress.getByName(name) == ip
                } != true) throw CertificateException()
        }
    }

    /** Bounded RFC 6455 subset for the desktop's single-frame JSON protocol.
     * No redirects, extension negotiation, audio, clipboard or plaintext transport. */
    private class Session(override val address: String, private val socket: SSLSocket) : Peer {
        private val random = SecureRandom()
        override val clipboard = ClipboardChannel(::send)
        private lateinit var input: DataInputStream
        private lateinit var output: DataOutputStream
        val replies = ArrayBlockingQueue<JSONObject>(1)
        @Volatile var closed = false
            private set

        fun open() {
            input = DataInputStream(socket.inputStream.buffered())
            output = DataOutputStream(socket.outputStream.buffered())
            val key = Base64.getEncoder().encodeToString(ByteArray(16).also(random::nextBytes))
            output.writeBytes("GET /ws HTTP/1.1\r\nHost: $address\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
                "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: $key\r\n\r\n")
            output.flush()
            val header = StringBuilder()
            while (!header.endsWith("\r\n\r\n")) {
                check(header.length < 8192)
                header.append(input.readUnsignedByte().toChar())
            }
            val lines = header.toString().trimEnd().split("\r\n")
            check(lines.first().startsWith("HTTP/1.1 101 "))
            val headers = lines.drop(1).associate { it.substringBefore(':').lowercase() to it.substringAfter(':').trim() }
            val accept = MessageDigest.getInstance("SHA-1").digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").toByteArray())
            check(headers["sec-websocket-accept"] == Base64.getEncoder().encodeToString(accept))
            check(headers["upgrade"].equals("websocket", true) && headers["connection"].equals("upgrade", true))
        }

        fun send(message: JSONObject) = frame(1, message.toString().toByteArray())

        override fun commit(text: String, stillSelected: () -> Boolean): Result {
            val id = UUID.randomUUID().toString()
            val message = JSONObject().put("type", "commit_text").put("id", id).put("text", text)
            synchronized(this) {
                if (closed || !stillSelected()) return Result.CONNECTION_FAILED
                send(message)
            }
            return ack(replies.poll(10, TimeUnit.SECONDS), id)
        }

        @Synchronized private fun frame(opcode: Int, bytes: ByteArray) {
            check(!closed && bytes.size <= 65535)
            output.writeByte(128 or opcode)
            if (bytes.size < 126) output.writeByte(128 or bytes.size) else {
                output.writeByte(128 or 126)
                output.writeShort(bytes.size)
            }
            val mask = ByteArray(4).also(random::nextBytes)
            output.write(mask)
            bytes.forEachIndexed { i, b -> output.writeByte(b.toInt() xor mask[i % 4].toInt()) }
            output.flush()
        }

        fun nextMessage(): JSONObject {
            while (true) {
                val op = input.readUnsignedByte()
                val size = input.readUnsignedByte()
                check(size <= 126 && (op == 129 || size < 126))
                val length = if (size == 126) input.readUnsignedShort() else size
                check(length <= 16384)
                val data = ByteArray(length).also { input.readFully(it) }
                when (op) {
                    129 -> return JSONObject(String(data, Charsets.UTF_8))
                    137 -> frame(10, data)
                    138 -> Unit
                    else -> throw java.io.IOException()
                }
            }
        }

        fun listen() {
            kotlin.concurrent.thread(isDaemon = true, name = "OpenLess-computer") {
                try {
                    while (!closed) {
                        val msg = nextMessage()
                        if (msg.opt("type") == "commit_text_ack") check(replies.offer(msg))
                        else clipboard.receive(msg)
                    }
                } catch (_: Exception) {
                    // Neither peer errors nor the original request belong in logs.
                } finally { router.remove(this@Session) }
            }
        }

        override fun close() {
            closed = true
            replies.offer(JSONObject())
            runCatching { socket.close() }
            clipboard.revoke()
        }
    }
}
