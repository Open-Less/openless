package com.openless.app

import java.io.File
import java.io.InputStream

/** Caller serializes staging before creating an actor. Publish the receipt last so a
 * killed upgrade cannot be mistaken for a complete installation on the next start. */
internal object NativeImeAssets {
    private val lexicons = listOf("base.olx", "characters.olx", "english.olx", "wubi86.olx", "wubi98.olx",
        "manifest.json", "native-olx-sources.json")
    private val models = listOf("char-3gram.olzhng1", "word-3gram.olzhng1", "native-lm-manifest.json")

    fun stage(directory: File, version: String, packaged: Set<String>, includeModels: Boolean, open: (String) -> InputStream) {
        val withModels = includeModels && packaged.containsAll(models)
        val names = (if (withModels) lexicons + models else lexicons).filter { it in packaged }
        val receipt = File(directory, ".native-assets-v2")
        fun signature() = (listOf(version) + names.map { "$it:${File(directory, it).length()}" }).joinToString("\n")
        if (receipt.isFile && names.all { File(directory, it).length() > 0 } &&
            (withModels || models.none { File(directory, it).exists() }) && receipt.readText() == signature()) return

        if (receipt.exists()) check(receipt.delete())
        for (name in lexicons + models) {
            val target = File(directory, name)
            if (name !in names) {
                // Do not pair a newly installed dictionary with an old, unbundled model.
                if (target.exists()) check(target.delete())
                continue
            }
            val temporary = File(directory, "$name.tmp")
            open(name).use { input -> temporary.outputStream().use { output -> input.copyTo(output) } }
            check(temporary.length() > 0 && temporary.renameTo(target)) { "Failed to stage native IME asset: $name" }
        }
        val temporary = File(directory, "${receipt.name}.tmp")
        temporary.writeText(signature())
        check(temporary.renameTo(receipt))
    }
}
