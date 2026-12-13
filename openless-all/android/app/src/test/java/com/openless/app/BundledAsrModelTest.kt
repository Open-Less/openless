package com.openless.app

import java.io.File
import java.security.MessageDigest
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class BundledAsrModelTest {
    @get:Rule val temp = TemporaryFolder()

    private val payload = listOf("encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt")
        .associateWith { it.toByteArray() }
    private val manifest = payload.map { (file, bytes) ->
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        "$file\t${bytes.size}\t$digest"
    }
    private fun modelDir() = File(temp.root, "models/sherpa-onnx/zipformer-zh-14m-streaming")

    @Test fun publishesAtStoreDestinationAndDoesNotOpenAssetsAgain() {
        val destination = modelDir()
        var opens = 0
        BundledAsrModel.install(destination, manifest) {
            assertFalse(destination.exists())
            opens++
            payload.getValue(it).inputStream()
        }
        assertEquals(4, opens)
        assertTrue(destination.resolve(".openless-model-ready").isFile)
        payload.forEach { (file, bytes) -> assertArrayEquals(bytes, destination.resolve(file).readBytes()) }
        BundledAsrModel.install(destination, manifest) { error("already installed") }
    }

    @Test fun corruptAssetDoesNotReplaceExistingIncompleteModel() {
        val destination = modelDir().apply { mkdirs() }
        destination.resolve("partial").writeText("preserve me")
        assertThrows(IllegalStateException::class.java) {
            BundledAsrModel.install(destination, manifest) {
                ByteArray(payload.getValue(it).size).inputStream()
            }
        }
        assertEquals(listOf("partial"), destination.list()!!.toList())
        assertEquals(listOf(".zipformer-zh-14m-streaming.bundle.lock", destination.name),
            destination.parentFile!!.list()!!.sorted())
        BundledAsrModel.install(destination, manifest) { payload.getValue(it).inputStream() }
        assertTrue(destination.resolve(".openless-model-ready").isFile)
        assertFalse(destination.resolve("partial").exists())
    }
}
