package com.openless.app.mainui.screens

import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

@RunWith(Parameterized::class)
class NativeProviderEndpointTest(private val defaultEndpoint: String, private val endpoint: String, private val valid: Boolean) {
    @Test fun validatesUsingDescriptorTransportInsteadOfSettingsPageKind() {
        val descriptor = NativeProviderDescriptor("provider", "label", "api_key", defaultEndpoint)
        assertEquals(endpoint, valid, NativeScreenData.validProviderEndpoint(endpoint, descriptor))
    }
    companion object {
        @JvmStatic @Parameterized.Parameters(name = "{0} -> {1}: {2}")
        fun cases(): List<Array<Any>> = listOf(
            arrayOf("wss://dashscope.aliyuncs.com/api-ws/v1/realtime", "wss://dashscope.aliyuncs.com/api-ws/v1/realtime", true),
            arrayOf("wss://api.openai.com/v1/realtime", "ws://192.168.1.2:8080/realtime", true),
            arrayOf("https://api.openai.com/v1", "wss://api.openai.com/v1", false),
            arrayOf("https://api.openai.com/v1", "http://192.168.1.2:1234/v1", true),
            arrayOf("wss://host/realtime", "file:///tmp/test", false),
            arrayOf("wss://host/realtime", "wss://user:secret@host/realtime", false),
            arrayOf("wss://host/realtime", "wss://host/realtime?token=secret", false),
            arrayOf("wss://host/realtime", "wss://host/realtime#secret", false),
            arrayOf("wss://host/realtime", "wss:///realtime", false),
            arrayOf("wss://host/realtime", "not a url", false),
            arrayOf("https://host/v1", "ftp://host/v1", false)
        )
    }
}
