package com.openless.app

import org.json.JSONObject

/** Explicit grey-rollout factory; not referenced by the old IME/controller. Default is OFF. */
object ImeActorNativeBridge {
    fun create(enabled: Boolean = false): ImeActorBridge = ImeActorBridge(enabled) {
        object : ImeActorTransport {
            override fun create(configJson: String): String {
                val response = JSONObject(OpenLessNative.nativeImeActorCreate(configJson))
                check(response.optBoolean("ok", false)) { "ime_actor_create_rejected" }
                return response.getString("handle")
            }
            override fun dispatch(handle: String, frame: String): String =
                OpenLessNative.nativeImeActorDispatchJson(handle, frame)
            override fun destroy(handle: String): String {
                val response = OpenLessNative.nativeImeActorDestroy(handle)
                val reply = JSONObject(response)
                check(reply.optBoolean("ok", false) || reply.optString("error") == "destroyed") { "ime_actor_destroy_rejected" }
                return response
            }
        }
    }
}
