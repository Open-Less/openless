import java.io.ByteArrayInputStream
import java.io.InputStream
import java.io.SequenceInputStream
import java.util.Collections

private val prefix = "OPENLESS_ANDROID_HOST_META_V1:".toByteArray(Charsets.US_ASCII)
private fun elfHeader(): ByteArray = ByteArray(64).also {
    it[0] = 0x7f; it[1] = 0x45; it[2] = 0x4c; it[3] = 0x46
    it[4] = 2; it[5] = 1; it[18] = 183.toByte()
}
private fun frame(json: String, terminate: Boolean = true): ByteArray =
    prefix + json.toByteArray(Charsets.US_ASCII) + if (terminate) byteArrayOf(0) else byteArrayOf()
private fun bytes(json: String): InputStream = ByteArrayInputStream(elfHeader() + frame(json))
private const val valid = "{\"schemaVersion\":1,\"phase\":\"complete-fixture\",\"readyForDistribution\":true}"
private var checks = 0
private fun reject(name: String, input: InputStream, message: String) {
    val error = runCatching { input.use { requireDistributionReadyHost(it) } }.exceptionOrNull()
    check(error is IllegalStateException && error.message?.contains(message) == true) {
        "$name expected rejection containing '$message', actual $error"
    }
    checks++
}
private fun accept(name: String, input: InputStream) {
    val metadata = input.use { requireDistributionReadyHost(it) }
    check(metadata.schemaVersion == 1 && metadata.phase.isNotBlank() && metadata.readyForDistribution) { name }
    checks++
}
private fun sequence(vararg streams: InputStream): InputStream = SequenceInputStream(Collections.enumeration(streams.toList()))

private class ZeroPadding(private var remaining: Long) : InputStream() {
    var largestRequest = 0
    override fun read(): Int = if (remaining == 0L) -1 else { remaining--; 0 }
    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        largestRequest = maxOf(largestRequest, length)
        check(length <= 64 * 1024) { "Scanner tried to allocate/read a whole native library" }
        if (remaining == 0L) return -1
        val count = minOf(remaining, length.toLong()).toInt()
        buffer.fill(0, offset, offset + count)
        remaining -= count
        return count
    }
}

fun main(arguments: Array<String>) {
    accept("synthetic schema-1 ready record", bytes(valid))
    accept("reordered fields", bytes("{\"phase\":\"fixture\",\"readyForDistribution\":true,\"schemaVersion\":1}"))
    accept("escaped strings", bytes("{\"schemaVersion\":1,\"phase\":\"a\\\"b\\u0041\\uD83D\\uDE00\",\"readyForDistribution\":true}"))
    reject("missing marker/old host", ByteArrayInputStream(elfHeader() + ByteArray(256)), "Missing native host metadata")
    reject("partial Core host", bytes(valid.replace("true", "false")), "not readyForDistribution")
    reject("wrong schema", bytes(valid.replace("\"schemaVersion\":1", "\"schemaVersion\":2")), "Unsupported native host metadata schemaVersion")
    reject("string schema", bytes(valid.replace("\"schemaVersion\":1", "\"schemaVersion\":\"1\"")), "schemaVersion must be an integer")
    reject("decimal schema", bytes(valid.replace("\"schemaVersion\":1", "\"schemaVersion\":1.0")), "schemaVersion must be an integer")
    reject("truthy string", bytes(valid.replace(":true", ":\"true\"")), "must be a boolean")
    reject("empty phase", bytes(valid.replace("complete-fixture", "")), "phase must be non-empty")
    reject("blank phase", bytes(valid.replace("complete-fixture", "  ")), "phase must be non-empty")
    reject("array", bytes("[]"), "Malformed native host metadata JSON")
    reject("trailing junk", bytes(valid + "junk"), "Trailing data")
    reject("trailing object", bytes(valid + "{}"), "Trailing data")
    reject("trailing comma", bytes(valid.dropLast(1) + ",}"), "Trailing metadata comma")
    reject("missing field", bytes("{\"schemaVersion\":1,\"phase\":\"fixture\"}"), "Missing native host metadata field")
    reject("unknown field", bytes(valid.dropLast(1) + ",\"extra\":true}"), "Unsupported schema-1")
    reject("duplicate field", bytes(valid.dropLast(1) + ",\"phase\":\"second\"}"), "Duplicate native host metadata field")
    reject("duplicate escaped field", bytes(valid.dropLast(1) + ",\"ph\\u0061se\":\"second\"}"), "Duplicate native host metadata field")
    reject("bad escape", bytes(valid.replace("complete-fixture", "\\q")), "Malformed metadata string escape")
    reject("unpaired surrogate", bytes(valid.replace("complete-fixture", "\\uD800")), "Unpaired metadata surrogate")
    reject("control in JSON string", bytes(valid.replace("complete-fixture", "x\ny")), "Unescaped control")
    reject("not NUL terminated", ByteArrayInputStream(elfHeader() + frame(valid, false)), "not NUL terminated")
    val maximumPhaseLength = 4096 - valid.length + "complete-fixture".length
    accept("exactly 4096 ASCII metadata bytes", bytes(valid.replace("complete-fixture", "x".repeat(maximumPhaseLength))))
    reject("one byte over metadata bound", bytes(valid.replace("complete-fixture", "x".repeat(maximumPhaseLength + 1))), "exceeds 4096")
    reject("oversized metadata", bytes(valid.replace("complete-fixture", "x".repeat(4097))), "exceeds 4096")
    reject("non-ASCII metadata", ByteArrayInputStream(elfHeader() + prefix + byteArrayOf(0xc3.toByte(), 0xa9.toByte(), 0)), "must be ASCII")
    reject("duplicate identical markers", ByteArrayInputStream(elfHeader() + frame(valid) + frame(valid)), "Duplicate native host metadata marker")
    reject("duplicate inconsistent markers", ByteArrayInputStream(elfHeader() + frame(valid) + frame(valid.replace("true", "false"))), "Duplicate native host metadata marker")
    for (split in 1 until prefix.size) {
        accept("prefix straddles 64KiB boundary at $split", ByteArrayInputStream(
            elfHeader() + ByteArray(64 * 1024 - split - 64) + frame(valid)))
    }
    val shortReads = object : ByteArrayInputStream(elfHeader() + frame(valid)) {
        override fun read(buffer: ByteArray, offset: Int, length: Int): Int = super.read(buffer, offset, minOf(1, length))
    }
    accept("one-byte short reads", shortReads)
    val padding = ZeroPadding(300L * 1024 * 1024)
    accept("300MiB streamed padding without whole-file materialization", sequence(
        ByteArrayInputStream(elfHeader() + frame(valid)), padding))
    check(padding.largestRequest <= 64 * 1024)
    val latePadding = ZeroPadding(2L * 1024 * 1024)
    reject("duplicate after distant padding is still detected", sequence(
        ByteArrayInputStream(elfHeader() + frame(valid)), latePadding, ByteArrayInputStream(frame(valid))),
        "Duplicate native host metadata marker")
    val partial = valid.replace("complete-fixture", "repository-bootstrap").replace("true", "false")
    check(bytes(partial).use { requireLocalDebugHost(it) }.readyForDistribution == false); checks++
    for (json in listOf(valid, partial.replace("repository-bootstrap", "unknown-phase"),
        partial.replace("\"schemaVersion\":1", "\"schemaVersion\":2"))) {
        check(runCatching { bytes(json).use { requireLocalDebugHost(it) } }.isFailure); checks++
    }
    val acknowledgement = "I_ACCEPT_INCOMPLETE_NATIVE_DEBUG"
    requireLocalDebugAcceptancePolicy(acknowledgement, listOf("arm64-v8a"), false, false); checks++
    for (args in listOf(
        Triple("", listOf("arm64-v8a"), false),
        Triple("true", listOf("arm64-v8a"), false),
        Triple(acknowledgement, listOf("x86_64"), false),
        Triple(acknowledgement, listOf("arm64-v8a", "x86_64"), false),
        Triple(acknowledgement, listOf("arm64-v8a"), true)
    )) {
        check(runCatching { requireLocalDebugAcceptancePolicy(args.first, args.second, args.third, false) }.isFailure); checks++
    }
    check(runCatching { requireLocalDebugAcceptancePolicy(acknowledgement, listOf("arm64-v8a"), false, true) }.isFailure); checks++
    check(arguments.size <= 1) { "Optional single argument: current partial native library to reject" }
    if (arguments.isNotEmpty()) {
        reject("real partial Rust host remains non-distributable", java.io.File(arguments[0]).inputStream(), "not readyForDistribution")
    }
    println("Native host metadata fixtures: $checks checks passed (synthetic format/gate tests only, NOT feature-complete APK acceptance)")
}
