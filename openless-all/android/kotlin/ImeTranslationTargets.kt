package com.openless.app

import android.view.View
import android.widget.PopupMenu
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CompletableFuture

/** Shares application translation targets read-only; no main-app settings are mutated. */
internal object ImeTranslationTargets {
    private fun load(anchor: View): CompletableFuture<List<Pair<String,String>>> {
        val saved=anchor.context.getSharedPreferences("native-translation-page",0).getString("targets",null)
        return CompletableFuture.supplyAsync {
            val response=JSONObject(OpenLessNative.nativeInvoke("get_native_translation_config","{}"))
            check(response.optBoolean("ok"))
            val config=response.getJSONObject("value")
            val targets=if(saved!=null) JSONArray(saved) else JSONArray().put(config.getString("targetLanguage"))
            val catalog=config.getJSONArray("catalog")
            (0 until targets.length()).mapNotNull { i ->
                val name=targets.getString(i)
                (0 until catalog.length()).map { catalog.getJSONObject(it) }.firstOrNull {
                    it.getString("nativeName")==name || it.getString("code")==name
                }?.let { name to it.getString("code").substringBefore('-') }
            }.distinct()
        }
    }
    fun initialize(anchor: View, valid: () -> Boolean, select: (String) -> Unit) {
        load(anchor).whenComplete { targets,error -> anchor.post {
            if(error==null && valid()) targets.firstOrNull { it.second in listOf("zh","en","ja","ko") }?.let { select(it.second) }
        } }
    }
    fun show(anchor: View, valid: () -> Boolean, select: (String) -> Unit) {
        load(anchor).whenComplete { targets,error -> anchor.post {
            if(!valid()) return@post
            if(error!=null || targets.isNullOrEmpty()) {
                Toast.makeText(anchor.context,"请先在翻译设置中选择目标语言",Toast.LENGTH_SHORT).show()
            } else {
                val menu=PopupMenu(anchor.context,anchor.findViewWithTag<View>("ime-tool-target-language") ?: anchor)
                targets.forEachIndexed { i,target -> menu.menu.add(0,i,i,target.first) }
                menu.setOnMenuItemClickListener {
                    if(valid()) {
                        val code=targets[it.itemId].second
                        if(code in listOf("zh","en","ja","ko")) select(code)
                        else Toast.makeText(anchor.context,"当前输入法翻译后端暂不支持此语言",Toast.LENGTH_SHORT).show()
                    }; true
                }
                menu.show()
            }
        } }
    }
}
