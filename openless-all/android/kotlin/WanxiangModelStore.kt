package com.openless.app

import java.io.File
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.concurrent.CancellationException

/** The optional model is user data, never part of the replaceable APK asset tree. */
internal class WanxiangModelStore(
    val directory: File,
    private val expectedSha256: String = SHA256,
    val expectedSize: Long = SIZE,
) {
    companion object {
        const val NAME = "wanxiang-lts-zh-hans.gram"
        const val URL = "https://github.com/amzxyz/rime-wanxiang-data/releases/download/LTS/wanxiang-lts-zh-hans.gram"
        const val SHA256 = "9dee9f9135e46dd953cfd4d233d566d839f2447738503d6047211b2313ef8bf6"
        const val SIZE = 383928364L
    }
    val model get() = File(directory, NAME)
    val temporary get() = File(directory, "$NAME.part")

    fun valid(): Boolean {
        if (!model.isFile || model.length() != expectedSize) return false
        return runCatching {
            val digest = MessageDigest.getInstance("SHA-256")
            model.inputStream().use { input ->
                val buffer = ByteArray(128 * 1024)
                while (true) { val count = input.read(buffer); if (count < 0) break; digest.update(buffer, 0, count) }
            }
            digest.digest().hex() == expectedSha256
        }.getOrDefault(false)
    }

    /** Preserve a verified older data-directory model before an APK asset-tree upgrade. */
    fun adoptExisting(shared: File) {
        if (model.exists()) return
        val previous = WanxiangModelStore(shared, expectedSha256, expectedSize)
        if (!previous.valid()) return
        check(directory.mkdirs() || directory.isDirectory)
        // Android SELinux may prohibit hard links even within an app's own data directory.
        // Moving within filesDir is atomic and needs no duplicate model allocation.
        Files.move(previous.model.toPath(), model.toPath(), StandardCopyOption.ATOMIC_MOVE)
    }

    /** fsync and atomic rename on the same filesystem; no partial model is visible to Rime. */
    fun download(input: InputStream, cancelled: () -> Boolean, progress: (Long) -> Unit, install: (() -> Unit) -> Unit) {
        check(directory.mkdirs() || directory.isDirectory)
        temporary.delete()
        try {
            val digest = MessageDigest.getInstance("SHA-256")
            var received = 0L
            input.use { source -> temporary.outputStream().use { output ->
                val buffer = ByteArray(128 * 1024)
                while (true) {
                    if (cancelled()) throw CancellationException()
                    val count = source.read(buffer)
                    if (count < 0) break
                    received += count
                    check(received <= expectedSize) { "下载文件超出预期大小（$expectedSize 字节），未安装，请更新应用后重试" }
                    output.write(buffer, 0, count); digest.update(buffer, 0, count)
                    progress(received)
                }
                output.flush(); output.fd.sync()
            } }
            check(received == expectedSize) { "模型下载不完整：$received / $expectedSize 字节，请检查网络后重试" }
            check(digest.digest().hex() == expectedSha256) { "模型 SHA-256 校验失败，未安装：文件损坏或官方 LTS 已更新，请更新应用后重试" }
            if (cancelled()) throw CancellationException()
            install {
                if (cancelled()) throw CancellationException()
                Files.move(temporary.toPath(), model.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
            }
        } finally { temporary.delete() }
    }

    /** Symlinks cost no second 384 MB copy; Android SELinux forbids app-created hard links. */
    fun syncTo(shared: File, verified: Boolean) {
        val target = File(shared, NAME)
        if (!verified) {
            check(!Files.exists(target.toPath(), java.nio.file.LinkOption.NOFOLLOW_LINKS) || target.delete()) { "Cannot remove invalid model" }
            return
        }
        if (target.exists() && Files.isSameFile(model.toPath(), target.toPath())) return
        val staging = File(shared, "$NAME.link")
        staging.delete()
        try {
            Files.createSymbolicLink(staging.toPath(), model.toPath())
            Files.move(staging.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } finally { staging.delete() }
    }

    fun changeAndReload(mutation: () -> Unit, sync: (Boolean) -> Unit, reload: () -> Unit,
                        unavailable: (Throwable) -> Unit) {
        // Cancellation before atomic replacement leaves the active model untouched.
        mutation()
        try {
            sync(valid())
            reload()
        } catch (error: Exception) {
            // Detach only the engine links. Keep verified user data for a later retry.
            runCatching { sync(false); reload() }.onFailure(unavailable)
            throw error
        }
    }

    fun delete() {
        check(!temporary.exists() || temporary.delete()) { "Cannot delete temporary download" }
        check(!model.exists() || model.delete()) { "Cannot delete model" }
    }
    private fun ByteArray.hex() = joinToString("") { "%02x".format(it) }
}
