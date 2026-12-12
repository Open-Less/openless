package com.openless.app
import org.json.JSONObject
object OpenLessNative {
    init { System.load(System.getenv("IME_LIVE_JNI_LIBRARY")) }
    @JvmStatic external fun nativeRemoteMicrophoneCall(args: String): String
}
fun main(args: Array<String>) {
    val pairing = JSONObject(java.io.File(args[0]).readText())
    fun call(request: JSONObject): JSONObject {
        val reply = JSONObject(OpenLessNative.nativeRemoteMicrophoneCall(request.toString()))
        check(reply.getBoolean("ok")) { reply.toString() }
        return reply.getJSONObject("value")
    }
    check(call(JSONObject().put("action","status")).getString("state") == "WAIT_PEER")
    for (qr in listOf(false,true)) {
        val request = JSONObject(pairing.toString()).put("action","pair")
        if (!qr) request.remove("cert_sha256")
        val result = call(request)
        check(result.getString("state") == "BOUND")
        val epoch = result.getLong("epoch")
        fun action(name: String) = JSONObject().put("action",name).put("epoch",epoch)
        call(action("connect")); call(action("heartbeat")); call(action("start"))
        check(call(action("pcm").put("pcm","AQACAA==")).getLong("sequence") == 0L)
        check(call(action("pcm").put("pcm","AwAEAA==")).getLong("sequence") == 1L)
        if (!qr) call(action("stop"))
        call(action("unbind"))
        val revoked = JSONObject(OpenLessNative.nativeRemoteMicrophoneCall(action("pcm").put("pcm","AQACAA==").toString()))
        check(!revoked.getBoolean("ok"))
        check(call(JSONObject().put("action","status")).getString("state") == "UNBOUND")
        println("real JNI: ${if(qr) "QR pin + active unbind" else "manual PAKE + explicit stop"} passed")
    }
}
