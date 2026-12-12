package com.openless.app

import android.content.Context
import java.io.File
import java.util.concurrent.Executors

internal object WanxiangModels {
    fun store(context: Context) = WanxiangModelStore(File(context.filesDir, "wanxiang-model-v1"))
    @Volatile private var controller: WanxiangModelDownload? = null
    @Synchronized fun get(context: Context): WanxiangModelDownload {
        controller?.let { return it }
        val app = context.applicationContext
        val store = store(app)
        val source = WanxiangHttpSource(diagnostic = { android.util.Log.i("WanxiangModel", it) })
        return WanxiangModelDownload(store, Executors.newSingleThreadExecutor(), {
            source.reset()
            check(store.directory.mkdirs() || store.directory.isDirectory) { "无法创建模型存储目录，请检查应用存储权限" }
            check(store.directory.usableSpace >= store.expectedSize + 16L * 1024 * 1024) { "存储空间不足：请至少留出 400 MB 后重试" }
            source.connect()
        }, { source.cancel() }, { mutation -> OpenLessRime.changeWanxiangModel(app, mutation) },
            failure = { phase, bytes, error -> android.util.Log.e("WanxiangModel", "phase=$phase bytes=$bytes/${store.expectedSize}", error) }
        ).also { controller = it }
    }
}
