package com.openless.app.mainui.compose.bridge

import android.content.Context
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.NativeListPage
import com.openless.app.mainui.screens.NativeMainCapabilities
import com.openless.app.mainui.screens.NativeScreenData
import com.openless.app.mainui.screens.NativeVocabulary
import org.json.JSONObject

/** Typed capability seam. Wire commands and JSON remain private to this adapter. */
interface Issue14NativePort {
    fun openScope(): NativeCommandQueue.Scope

    fun initialize(
        context: Context,
        scope: NativeCommandQueue.Scope,
        onResult: (Result<Unit>) -> Unit,
    ): NativeCommandQueue.Call

    fun loadCapabilities(
        scope: NativeCommandQueue.Scope,
        onResult: (Result<NativeMainCapabilities>) -> Unit,
    ): NativeCommandQueue.Call

    fun loadVocabulary(
        scope: NativeCommandQueue.Scope,
        onResult: (Result<NativeListPage<NativeVocabulary>>) -> Unit,
    ): NativeCommandQueue.Call

    fun setVocabularyEnabled(
        scope: NativeCommandQueue.Scope,
        id: String,
        enabled: Boolean,
        onResult: (Result<Boolean>) -> Unit,
    ): NativeCommandQueue.Call
}

class GatewayIssue14NativePort(private val gateway: NativeUiGateway) : Issue14NativePort {
    override fun openScope(): NativeCommandQueue.Scope = gateway.openScope()

    override fun initialize(
        context: Context,
        scope: NativeCommandQueue.Scope,
        onResult: (Result<Unit>) -> Unit,
    ): NativeCommandQueue.Call = gateway.initialize(context, scope) { result ->
        onResult(result.map { Unit })
    }

    override fun loadCapabilities(
        scope: NativeCommandQueue.Scope,
        onResult: (Result<NativeMainCapabilities>) -> Unit,
    ): NativeCommandQueue.Call = gateway.invoke(
        scope,
        command = "get_native_capabilities",
        decode = NativeScreenData::capabilities,
        onResult = onResult,
    )

    override fun loadVocabulary(
        scope: NativeCommandQueue.Scope,
        onResult: (Result<NativeListPage<NativeVocabulary>>) -> Unit,
    ): NativeCommandQueue.Call = gateway.invoke(
        scope,
        command = "list_vocab",
        decode = NativeScreenData::vocabulary,
        onResult = onResult,
    )

    override fun setVocabularyEnabled(
        scope: NativeCommandQueue.Scope,
        id: String,
        enabled: Boolean,
        onResult: (Result<Boolean>) -> Unit,
    ): NativeCommandQueue.Call {
        require(id.isNotBlank()) { "Vocabulary identity is required" }
        return gateway.invoke(
            scope,
            command = "set_vocab_enabled",
            args = JSONObject().put("id", id).put("enabled", enabled),
            decode = NativeScreenData::completedMutation,
            onResult = onResult,
        )
    }
}
