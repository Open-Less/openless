package com.openless.app

import java.io.InputStream
import java.util.concurrent.CancellationException
import java.util.concurrent.Executor

/** One process-wide operation, independent of Activity lifetimes. All I/O runs on [executor]. */
internal class WanxiangModelDownload(
    private val store: WanxiangModelStore,
    private val executor: Executor,
    private val connect: () -> InputStream,
    private val disconnect: () -> Unit,
    private val apply: (() -> Unit) -> Unit,
    private val failure: (Phase, Long, Exception) -> Unit = { _, _, _ -> },
) {
    enum class Phase { CHECKING, ABSENT, DOWNLOADING, INSTALLING, INSTALLED, DELETING, CANCELLED, FAILED }
    data class State(val phase: Phase, val bytes: Long = 0, val installed: Boolean = false, val error: String? = null,
        val removable: Boolean = installed)
    @Volatile var state = State(Phase.CHECKING)
        private set
    @Volatile private var cancelled = false
    init {
        executor.execute {
            try {
                store.temporary.delete() // Recover from process death, never resume unverified bytes.
                state = if (store.valid()) State(Phase.INSTALLED, store.expectedSize, true)
                    else State(Phase.ABSENT, removable = store.model.exists())
            } catch (error: Exception) {
                failure(Phase.CHECKING, 0, error)
                state = State(Phase.FAILED, error = readableError(Phase.CHECKING, error))
            }
        }
    }
    @Synchronized fun download() {
        if (state.phase !in setOf(Phase.ABSENT, Phase.CANCELLED, Phase.FAILED)) return
        cancelled = false
        val previous = state.installed
        state = State(Phase.DOWNLOADING, installed = previous)
        executor.execute {
            try {
                if (cancelled) throw CancellationException()
                store.download(connect(), { cancelled }, { bytes -> state = State(Phase.DOWNLOADING, bytes, previous) }) { commit ->
                    synchronized(this) {
                        if (cancelled) throw CancellationException()
                        state = State(Phase.INSTALLING, store.expectedSize, previous)
                    }
                    apply(commit)
                }
                state = State(Phase.INSTALLED, store.expectedSize, true)
            } catch (error: Exception) {
                val failed = state
                if (!cancelled && error !is CancellationException) failure(failed.phase, failed.bytes, error)
                state = State(if (cancelled || error is CancellationException) Phase.CANCELLED else Phase.FAILED,
                    bytes = failed.bytes, installed = store.valid(), error = readableError(failed.phase, error), removable = store.model.exists())
            } finally { disconnect() }
        }
    }
    private fun readableError(phase: Phase, error: Exception): String {
        val stage = when (phase) {
            Phase.INSTALLING -> "模型安装 / Rime 重载失败"
            Phase.CHECKING -> "模型检查失败"
            Phase.DELETING -> "模型删除失败"
            else -> "模型下载失败"
        }
        val detail = when (error) {
            is java.net.SocketTimeoutException -> "网络连接或读取超时，请检查网络后重试"
            is java.net.UnknownHostException -> "无法解析下载服务器，请检查 DNS / 网络连接"
            is javax.net.ssl.SSLException -> "HTTPS 证书或握手失败，请检查设备时间与网络"
            else -> error.message?.takeIf { it.isNotBlank() } ?: error.javaClass.simpleName
        }
        return "$stage：$detail"
    }
    @Synchronized fun cancel() {
        if (state.phase != Phase.DOWNLOADING) return
        cancelled = true
        disconnect()
    }
    @Synchronized fun delete() {
        if (!state.removable || state.phase !in setOf(Phase.INSTALLED, Phase.FAILED, Phase.ABSENT, Phase.CANCELLED)) return
        state = State(Phase.DELETING, installed = true)
        executor.execute {
            try { apply { store.delete() }; state = State(Phase.ABSENT) }
            catch (error: Exception) { failure(Phase.DELETING, 0, error); state = State(Phase.FAILED, installed = store.valid(), error = readableError(Phase.DELETING, error), removable = store.model.exists()) }
        }
    }
}
