package com.openless.app

import android.content.res.AssetManager
import java.io.File

/** Resumes interrupted bundled-asset staging; markers are published after all leaves. */
internal object ImeAssetTree {
    fun prebuiltStamp(version:String,sourceMtime:Long) = "$version:$sourceMtime"
    fun copy(assets: AssetManager, source: String, target: File, marker: String = ""): Long =
        stage(source,target,{ assets.list(it).orEmpty() },{ assets.open(it) },marker)

    internal fun stage(source:String, target:File, list:(String)->Array<out String>, open:(String)->java.io.InputStream, marker:String=""):Long {
        val children = list(source)
        if (children.isEmpty()) {
            target.parentFile?.let { check(it.mkdirs() || it.isDirectory) }
            if (!target.isFile || target.length() == 0L) {
                val temporary = File(target.parentFile, target.name + ".tmp")
                open(source).use { input -> temporary.outputStream().use { input.copyTo(it) } }
                check(temporary.renameTo(target)) { "Cannot publish IME asset: $source" }
            }
            return target.lastModified()
        }
        check(target.mkdirs() || target.isDirectory) { "Cannot stage IME directory: $source" }
        var latest = 0L
        for (name in children.sortedBy { it == marker }) {
            require(name != "." && name != ".." && '/' !in name && '\\' !in name)
            latest = maxOf(latest, stage("$source/$name", File(target, name), list, open))
        }
        return latest
    }
}
