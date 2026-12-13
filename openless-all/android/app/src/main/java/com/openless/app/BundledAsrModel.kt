package com.openless.app

import android.content.Context
import java.io.File
import java.io.InputStream
import java.io.RandomAccessFile
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.security.MessageDigest

internal object BundledAsrModel {
    private const val assetPath = "models/sherpa-onnx/zipformer-zh-14m-streaming"
    private const val ready = ".openless-model-ready"

    // JNI supplies ModelStore::model_dir, including any configured custom root.
    @JvmStatic
    fun install(context: Context, directory: String) {
        context.assets.open("$assetPath/manifest.tsv").bufferedReader().use { manifest ->
            install(File(directory), manifest.readLines().drop(1)) { context.assets.open("$assetPath/$it") }
        }
    }

    @Synchronized
    internal fun install(destination: File, manifest: List<String>, open: (String) -> InputStream) {
        val files = manifest.map { line ->
            val (name, size, digest) = line.split('\t')
            require(name.matches(Regex("[a-z0-9][a-z0-9.-]*")))
            Triple(name, size.toLong(), digest)
        }
        require(files.size == 4 && files.map { it.first }.distinct().size == 4)
        val parent = checkNotNull(destination.parentFile)
        Files.createDirectories(parent.toPath())
        RandomAccessFile(File(parent, ".${destination.name}.bundle.lock"), "rw").use { lockFile ->
            lockFile.channel.lock().use {
                if (destination.resolve(ready).isFile && files.all { (name, size) ->
                    destination.resolve(name).let { it.isFile && it.length() == size }
                }) return

                val staging = Files.createTempDirectory(parent.toPath(), ".${destination.name}.bundle-").toFile()
                try {
                    for ((name, size, expected) in files) {
                        val digest = MessageDigest.getInstance("SHA-256")
                        val count = open(name).use { source ->
                            staging.resolve(name).outputStream().use { output ->
                                java.security.DigestInputStream(source, digest).copyTo(output).also { output.fd.sync() }
                            }
                        }
                        check(count == size && digest.digest().joinToString("") { "%02x".format(it) } == expected) {
                            "Bundled ASR checksum/size mismatch: $name"
                        }
                    }
                    staging.resolve(ready).outputStream().use { it.write("ready\n".toByteArray()); it.fd.sync() }
                    // Never delete an incomplete user directory before the replacement has verified.
                    val previous = if (destination.exists()) {
                        val backup = Files.createTempDirectory(parent.toPath(), ".${destination.name}.previous-")
                        Files.move(destination.toPath(), backup.resolve("model"), ATOMIC_MOVE)
                        backup.toFile()
                    } else null
                    try {
                        Files.move(staging.toPath(), destination.toPath(), ATOMIC_MOVE)
                    } catch (failure: Exception) {
                        previous?.let { Files.move(it.resolve("model").toPath(), destination.toPath(), ATOMIC_MOVE) }
                        throw failure
                    }
                    previous?.deleteRecursively()
                } finally {
                    staging.deleteRecursively()
                }
            }
        }
    }
}
