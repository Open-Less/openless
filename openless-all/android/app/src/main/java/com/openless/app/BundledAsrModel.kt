package com.openless.app

import android.content.Context
import java.io.File
import java.io.InputStream
import java.io.RandomAccessFile
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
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
                val installing = destination.resolve(".openless-model-installing").toPath()
                if (!Files.exists(installing) && destination.resolve(ready).isFile && files.all { (name, size) ->
                    destination.resolve(name).let { it.isFile && it.length() == size }
                }) return

                // Reuse our private staging location after process death. Never walk or
                // remove the model directory (or anything not owned by the bundle).
                val staging = parent.resolve(".${destination.name}.bundle-stage")
                if (!staging.mkdir()) check(Files.isDirectory(staging.toPath(), java.nio.file.LinkOption.NOFOLLOW_LINKS))
                try {
                    for ((name, size, expected) in files) {
                        Files.deleteIfExists(staging.resolve(name).toPath())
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
                    if (!destination.mkdir()) check(Files.isDirectory(destination.toPath(), java.nio.file.LinkOption.NOFOLLOW_LINKS))
                    if (!Files.exists(installing)) Files.createFile(installing)
                    Files.deleteIfExists(destination.resolve(ready).toPath())
                    for ((name) in files) {
                        Files.move(staging.resolve(name).toPath(), destination.resolve(name).toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
                    }
                    Files.createFile(destination.resolve(ready).toPath())
                } finally {
                    for ((name) in files) Files.deleteIfExists(staging.resolve(name).toPath())
                    staging.delete()
                }
                Files.delete(installing)
            }
        }
    }
}
