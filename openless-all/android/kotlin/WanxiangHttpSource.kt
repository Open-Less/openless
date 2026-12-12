package com.openless.app

import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

/** Explicit HTTPS-only redirects; never leak signed Release URLs into user errors/logs. */
internal class WanxiangHttpSource(
    private val url: String = WanxiangModelStore.URL,
    private val expectedSize: Long = WanxiangModelStore.SIZE,
    private val open: (URL) -> HttpURLConnection = { it.openConnection() as HttpURLConnection },
    private val diagnostic: (String) -> Unit = {},
) {
    private val lock = Any()
    private var connection: HttpURLConnection? = null
    @Volatile private var cancelled = false
    fun reset() { cancelled = false }
    fun close() { synchronized(lock) { connection?.disconnect(); connection = null } }
    fun cancel() { cancelled = true; close() }
    fun connect(): InputStream {
        var target = URL(url)
        repeat(6) { hop ->
            check(target.protocol == "https") { "模型下载拒绝不安全的 HTTP 重定向" }
            if (cancelled) throw java.util.concurrent.CancellationException()
            val current = open(target)
            synchronized(lock) {
                if (cancelled) { current.disconnect(); throw java.util.concurrent.CancellationException() }
                connection = current
            }
            current.instanceFollowRedirects = false
            current.connectTimeout = 30_000
            current.readTimeout = 60_000
            current.useCaches = false // Release redirects carry expiring signed URLs.
            current.setRequestProperty("Accept-Encoding", "identity")
            current.setRequestProperty("User-Agent", "OpenLess-Android-Wanxiang/1")
            val status = current.responseCode
            diagnostic("HTTP $status host=${target.host} redirect=$hop")
            if (status in listOf(301, 302, 303, 307, 308)) {
                val location = current.getHeaderField("Location")
                close()
                check(!location.isNullOrBlank()) { "模型下载重定向缺少 Location" }
                target = URL(target, location)
            } else {
                check(status == 200) { "模型下载失败：HTTP $status（${target.host}），请检查网络后重试" }
                val length = current.contentLengthLong
                check(length == -1L || length == expectedSize) {
                    "官方模型大小已变化：预期 $expectedSize 字节，实际 $length；请更新应用，未安装未验证文件"
                }
                return current.inputStream
            }
        }
        error("模型下载重定向次数过多，请稍后重试")
    }
}
