package com.openless.app

import android.os.Looper
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.file.Files
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImeComputerActorTest {
    // The actor waits on Handler callbacks. Pump the simulated main thread until
    // the requested state is observable, rather than guessing a decoder latency.
    private fun await(condition: () -> Boolean) {
        val main = shadowOf(Looper.getMainLooper())
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (!condition()) {
            check(System.nanoTime() < deadline) { "computer actor timed out" }
            main.idle()
            Thread.yield()
        }
    }

    @Test fun computerCommitsRepeatedChoicesAndLiteralsOnlyWhileActive() {
        val library = System.getenv("IME_LIVE_JNI_LIBRARY")
        assumeTrue(!library.isNullOrBlank())
        // Robolectric's sandbox and the plain JVM actor tests use different class loaders.
        val isolated = Files.createTempFile("ime-computer-", ".so").toFile()
        try {
            java.io.File(requireNotNull(library)).copyTo(isolated, overwrite = true)
            System.load(isolated.absolutePath)
        } finally { isolated.delete() }
        val inserts = mutableListOf<String>()
        val active = AtomicBoolean(true)
        val port = ImeToolPort("1", active::get, computer = true) { inserts.add(it) }
        val choices = ConcurrentLinkedQueue<ImeLiveRow>()
        val receipts = ConcurrentLinkedQueue<ImeLiveReceipt>()
        val observed = object : ImeLivePort by port {
            override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean): CompletableFuture<ImeLiveReceipt> {
                // Lose focus after the actor has issued its grant, before dispatch.
                if (grant.getString("text") == "stale") active.set(false)
                return port.execute(grant, claim).thenApply { receipt -> receipts.add(receipt); receipt }
            }
        }
        val decoder = object : ImeLiveDecoder {
            override val predictionsEnabled = false
            override fun decode(raw: String) = CompletableFuture.completedFuture(
                if (raw == "nihao") listOf("你好") else emptyList())
        }
        val model = ImeLiveSession({ op, handle, payload -> OpenLessNative.nativeImeActorLiveCall(op, handle, payload) },
            observed, decoder, { raw, rows, _ ->
                if (raw == "nihao") rows.firstOrNull { it.text == "你好" }?.let { choices.add(it) }
            }, {}, requireNativeFullPinyin = false)
        val dir = Files.createTempDirectory("computer-lexicon").toFile()
        try {
            dir.resolve("zh.tsv").writeText("nihao\t你好\t100\n")
            dir.resolve("en.tsv").writeText("hello\t100\n")
            model.start(JSONObject().put("dataset", "100").put("replica", "auto").put("asset_dir", dir.absolutePath).toString())
            repeat(2) { index ->
                choices.clear()
                model.input("nihao")
                await { choices.isNotEmpty() }
                model.choose(choices.remove())
                await { receipts.size == index + 1 }
                assertEquals(List(index + 1) { "你好" }, inserts)
            }
            for (literal in listOf(" ", "A7", "\n")) {
                val count = inserts.size
                model.insertLiteral(literal)
                await { receipts.size == count + 1 }
                assertEquals(literal, inserts.last())
            }
            receipts.forEachIndexed { index, receipt ->
                assertEquals("applied", receipt.outcome)
                val state = checkNotNull(receipt.snapshot).state
                assertEquals((index + 2).toString(), state.getString("document_revision"))
                assertEquals("", state.getString("document"))
            }
            model.insertLiteral("stale")
            await { receipts.size == 6 }
            assertEquals("not_applied", receipts.last().outcome)
            assertEquals("6", receipts.last().snapshot?.state?.getString("document_revision"))
            assertEquals(listOf("你好", "你好", " ", "A7", "\n"), inserts)
        } finally {
            val closed = model.close()
            await { closed.isDone }
            dir.deleteRecursively()
        }
    }
}
