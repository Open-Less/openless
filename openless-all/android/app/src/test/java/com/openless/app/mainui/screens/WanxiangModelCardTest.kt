package com.openless.app.mainui.screens

import android.app.Activity
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import android.widget.ProgressBar
import com.openless.app.*
import com.openless.app.mainui.components.MainUiTheme
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.rules.TemporaryFolder
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.ByteArrayInputStream
import java.io.IOException
import java.security.MessageDigest
import java.time.Duration
import java.util.Locale
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class)
class WanxiangModelCardTest {
    @get:Rule val folder = TemporaryFolder()
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun labels(v: View) = all(v).filterIsInstance<TextView>().joinToString("\n") { it.text }
    private class Queue : Executor {
        val pending = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { pending.add(command) }
        fun run() { pending.removeFirst().run() }
    }
    @Test fun localizedCardAndDownloadFailureRetryInstallDelete() {
        val old = Locale.getDefault()
        try {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val activity = owner.get()
                val queue = Queue()
                val bytes = "verified model fixture".toByteArray()
                val digest = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
                val store = WanxiangModelStore(folder.newFolder(), digest, bytes.size.toLong())
                var fail = true
                val manager = WanxiangModelDownload(store, queue, {
                    if (fail) throw IOException("offline")
                    ByteArrayInputStream(bytes)
                }, {}, { it() })
                queue.run()
                for ((locale, title, hint) in listOf(
                    Triple(Locale.SIMPLIFIED_CHINESE, "万象整句模型", "未下载不影响基础离线输入"),
                    Triple(Locale.US, "Wanxiang sentence model", "Basic offline input works without downloading it"),
                    Triple(Locale.JAPANESE, "万象 文全体モデル", "未ダウンロードでも基本のオフライン入力は使えます")
                )) {
                    Locale.setDefault(locale)
                    val card = WanxiangModelCard(activity, MainUiTheme.light(), manager)
                    activity.setContentView(card)
                    assertTrue(labels(card).contains(title)); assertTrue(labels(card).contains(hint))
                    assertTrue(labels(card).contains(WanxiangModelStore.URL))
                }
                Locale.setDefault(Locale.US)
                val card = WanxiangModelCard(activity, MainUiTheme.light(), manager)
                activity.setContentView(card)
                val download = all(card).single { it.tag == "wanxiang_download" } as Button
                val delete = all(card).single { it.tag == "wanxiang_delete" } as Button
                val progress = all(card).single { it.tag == "wanxiang_progress" } as ProgressBar
                download.performClick()
                assertEquals("Cancel download", download.text.toString()); assertEquals(View.VISIBLE, progress.visibility)
                queue.run(); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(250))
                assertTrue(labels(card).contains("Operation failed")); assertEquals("Retry download", download.text.toString())
                fail = false; download.performClick(); queue.run()
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(250))
                assertEquals(View.GONE, download.visibility); assertEquals(View.VISIBLE, delete.visibility)
                delete.performClick(); queue.run(); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(250))
                assertTrue(labels(card).contains("Not downloaded")); assertFalse(store.model.exists())
            }
        } finally { Locale.setDefault(old) }
    }
}
