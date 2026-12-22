package com.openless.app

import android.content.Context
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
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLHandshakeException
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

/** One process-local LAN session. Call connect/send/disconnect off the UI thread.
 * No retry after a write: losing the ACK does not mean the insertion failed. */
object ImeComputerConnection {
    enum class Result { OK, INVALID_INPUT, CONNECTION_FAILED, AUTH_FAILED, CERT_FAILED, UNSUPPORTED, REJECTED, UNKNOWN }

    @Volatile private var active: Session? = null
    internal class Target(val address: String)
    private val current = kotlinx.coroutines.flow.MutableStateFlow<Target?>(null)
    internal val target: kotlinx.coroutines.flow.StateFlow<Target?> get() = current
    private fun prefs(context: Context) = context.getSharedPreferences("ime_computer", Context.MODE_PRIVATE)
    fun lastEndpoint(context: Context): String? = prefs(context).getString("address", null)
    fun endpoint(): String? = active?.takeUnless { it.closed }?.address
    fun isConnected() = endpoint() != null

    @Synchronized fun disconnect() {
        val previous = active
        active = null
        current.value = null
        previous?.close()
    }

    fun connect(context: Context, uri: String): Result = connect(context, parse(uri))
    fun connect(context: Context, address: String, pin: String, fingerprint: String): Result =
        connect(context, manual(address, pin, fingerprint))

    @Synchronized private fun connect(context: Context, pair: Pairing?): Result {
        disconnect()
        if (pair == null) return Result.INVALID_INPUT
        for (host in pair.hosts) {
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
                socket.connect(InetSocketAddress(host, pair.port), 3000)
                socket.startHandshake()
                session.open()
                session.send(JSONObject().put("type", "hello").put("deviceName", "OpenLess Android")
                    .put("pin", pair.pin).put("commit_text", true))
                val result = auth(session.nextMessage())
                if (result != Result.OK) return result
                socket.soTimeout = 75000 // server sends a WebSocket ping every 30s
                prefs(context).edit().putString("address", address).apply()
                active = session
                current.value = session.target
                session.listen()
                return Result.OK
            } catch (_: SSLHandshakeException) {
                return Result.CERT_FAILED
            } catch (_: java.net.ConnectException) {
                // Only try other advertised LAN addresses before establishing TCP.
                if (candidate?.connected == true) return Result.CONNECTION_FAILED
            } catch (_: java.net.NoRouteToHostException) {
                if (candidate?.connected == true) return Result.CONNECTION_FAILED
            } catch (_: java.net.SocketTimeoutException) {
                if (candidate?.connected == true) return Result.CONNECTION_FAILED
            } catch (_: Exception) {
                return Result.CONNECTION_FAILED
            } finally {
                if (candidate !== active) candidate?.close()
            }
        }
        return Result.CONNECTION_FAILED
    }

    @Synchronized internal fun sendText(text: String, expected: Target? = current.value): Result {
        if (!validText(text)) return Result.INVALID_INPUT
        val session = active?.takeUnless { it.closed } ?: return Result.CONNECTION_FAILED
        if (expected !== session.target) return Result.CONNECTION_FAILED
        val id = UUID.randomUUID().toString()
        val result = try {
            session.send(JSONObject().put("type", "commit_text").put("id", id).put("text", text))
            ack(session.replies.poll(10, TimeUnit.SECONDS), id)
        } catch (_: Exception) { Result.UNKNOWN }
        if (result == Result.UNKNOWN) disconnect()
        return result
    }

    internal fun validText(text: String) = text.length in 1..4096 && text.isNotBlank() &&
        text.none { it.isISOControl() || it == '\u2028' || it == '\u2029' } &&
        text.toByteArray().size <= 4096 && Charsets.UTF_8.newEncoder().canEncode(text)

    internal fun auth(reply: JSONObject) = when {
        reply.opt("type") != "auth" -> Result.CONNECTION_FAILED
        reply.opt("ok") != true -> Result.AUTH_FAILED
        reply.opt("commit_text") != true -> Result.UNSUPPORTED
        else -> Result.OK
    }

    internal fun ack(reply: JSONObject?, id: String): Result {
        if (reply == null || reply.opt("type") != "commit_text_ack" || reply.opt("id") != id) return Result.UNKNOWN
        return when (reply.opt("ok")) {
            true -> Result.OK
            false -> when (reply.opt("reason")) {
                "outcome-unknown", "duplicate" -> Result.UNKNOWN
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
        // The Linux desktop currently provisions IPv4 SANs, even on dual-stack LANs.
        val hosts = (primary.hosts + extra).distinct().sortedBy { ':' in it }.take(4)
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
    private class Session(val address: String, private val socket: SSLSocket) {
        val target = Target(address)
        private val random = SecureRandom()
        private lateinit var input: DataInputStream
        private lateinit var output: DataOutputStream
        val replies = ArrayBlockingQueue<JSONObject>(1)
        val connected get() = socket.isConnected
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
                    }
                } catch (_: Exception) {
                    // Neither peer errors nor the original request belong in logs.
                } finally { close() }
            }
        }

        fun close() {
            closed = true
            current.compareAndSet(target, null)
            replies.offer(JSONObject())
            runCatching { socket.close() }
        }
    }
}
