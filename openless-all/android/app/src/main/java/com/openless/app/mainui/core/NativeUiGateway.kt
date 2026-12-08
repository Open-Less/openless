package com.openless.app.mainui.core

import android.content.Context
import org.json.JSONObject

interface NativeUiGateway {
    fun openScope(): NativeCommandQueue.Scope
    fun initialize(context: Context, scope: NativeCommandQueue.Scope,
                   onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call
    fun <T> invoke(scope: NativeCommandQueue.Scope, command: String,
                   args: JSONObject = JSONObject(), decode: (Any) -> T,
                   onResult: (Result<T>) -> Unit): NativeCommandQueue.Call
}

interface NativeUiGatewayOwner { val nativeUiGateway: NativeUiGateway }

object NativeRuntimeGateway : NativeUiGateway {
    override fun openScope(): NativeCommandQueue.Scope = NativeRuntime.openScreenScope()
    override fun initialize(context: Context, scope: NativeCommandQueue.Scope,
                            onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call =
        NativeRuntime.initialize(context, scope, onResult)
    override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject,
                            decode: (Any) -> T, onResult: (Result<T>) -> Unit): NativeCommandQueue.Call =
        NativeRuntime.invoke(scope, command, args, decode, onResult)
}
