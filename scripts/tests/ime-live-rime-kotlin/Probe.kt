package com.openless.app
import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class ImeDecodedRows(rows: List<String>, val evidence: List<JSONObject?>) : ArrayList<String>(rows)
interface ImeLiveDecoder {
    fun decode(raw: String): CompletableFuture<List<String>>
    fun decodeIncremental(raw: String, enabled: Boolean): CompletableFuture<List<String>> = decode(raw)
    fun predict(before: String): CompletableFuture<List<String>>
}
object RimeTaskQueue { val executor = Executors.newSingleThreadExecutor() }
object OpenLessRime {
    @Volatile var response = JSONObject()
    @Volatile var echo = false
    val calls = java.util.concurrent.CopyOnWriteArrayList<Pair<String,String>>()
    fun initialize(context: Context) {}
    fun request(op: String, session: String = "", arg: String = ""): JSONObject {
        calls.add(op to arg)
        if (op == "create_exact") return JSONObject().put("session", "s")
        if (echo && op.startsWith("decode_")) {
            val input = arg.substringAfter('\n')
            return state(row(0, input.length)).put("input", input)
        }
        return response
    }
}
object ImeContactNames {
    fun names(context: Context): List<String> = emptyList()
    fun complete(raw: String, valid: List<String>, names: List<String>): List<String> = valid
}
private fun row(index: Int, end: Int = 5, revision: Int = 7): JSONObject = JSONObject()
    .put("text", "你好").put("index", index).put("revision", revision)
    .put("identity", "s:$revision:$index").put("source", "phrase")
    .put("consumeStart", 0).put("consumeEnd", end).put("fullConsumption", true)
private fun state(vararg rows: JSONObject): JSONObject = JSONObject()
    .put("session", "s").put("input", "nihao").put("commit", "").put("revision", 7)
    .put("structuredCandidates", JSONArray(rows.toList()))
private fun decode(value: JSONObject): List<String> {
    OpenLessRime.response = value
    val decoder = ImeLiveRimeDecoder(Context())
    return try { decoder.decode("nihao").get(5, TimeUnit.SECONDS) } finally { decoder.close() }
}
fun main() {
    try {
        check(decode(state(row(0))) == listOf("你好"))
        check(decode(state(row(0,2),row(1,5,6))).isEmpty())
        check(decode(state(row(0,2),row(1))) == listOf("你好"))
        for ((key,value) in listOf("identity" to "s:6:0", "index" to 1, "source" to JSONObject.NULL,
            "consumeStart" to 1, "fullConsumption" to false)) {
            check(decode(state(row(0).put(key,value))).isEmpty()) { key }
        }
        for ((key,value) in listOf("session" to "old", "input" to "ni", "commit" to "你好")) {
            check(decode(state(row(0)).put(key,value)).isEmpty()) { key }
        }
        val ranked = decode(state(row(0,2),row(1))) as ImeDecodedRows
        check(ranked.evidence.single()?.getInt("rank") == 1)
        check(ranked.evidence.single()?.getInt("consume_end") == 5)
        OpenLessRime.echo = true; OpenLessRime.calls.clear()
        val incremental = ImeLiveRimeDecoder(Context())
        for ((raw,enabled) in listOf("ni" to true,"nihao" to true,"niha" to true,"nihaoma" to false,"nihaomaa" to true)) {
            incremental.decodeIncremental(raw, enabled).get(5, TimeUnit.SECONDS)
        }
        val calls = OpenLessRime.calls.filter { it.first.startsWith("decode_") }
        check(calls.map { it.first } == listOf("decode_batch","decode_append","decode_batch","decode_batch","decode_append"))
        check(calls[1].second == "ni\nnihao")
        check(calls.last().second == "niha\nnihaomaa") // optional replay must not poison primary
        incremental.close(); OpenLessRime.echo = false
        val decoder = ImeLiveRimeDecoder(Context()); decoder.close()
        check(decoder.decode("nihao").get().isEmpty())
        println("PASS: 7 production Android decoder consumption/identity/evidence/incremental groups")
    } finally { RimeTaskQueue.executor.shutdownNow() }
}
