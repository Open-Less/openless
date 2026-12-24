package com.openless.app

import android.content.SharedPreferences

internal object ImeToolbarConfig {
    const val MAX_VISIBLE = 4
    // Keep the old direct-recording "voice" id retired; dictation opens a standby page.
    // No "modes" (键盘选择) tile in the common-functions grid: keyboard choice
    // is reached by long-pressing the 中/英 (or 符号) key, which opens the
    // compact mode/form popup. The id stays in `labels` so a previously
    // pinned toolbar slot keeps resolving instead of crashing.
    val tools = linkedMapOf("camera" to "拍照输入", "kaomoji" to "表情", "resize" to "键盘大小与位置", "customize" to "定制工具栏", "clipboard" to "剪切板", "translation" to "翻译", "polish" to "润色", "computer" to "输入到电脑", "floating" to "悬浮键盘", "onehand" to "单手模式", "system" to "切换输入法")
    val labels = linkedMapOf("camera" to "拍照输入", "symbols" to "常用符号", "polish" to "AI 润色", "translation" to "翻译", "computer" to "输入到电脑", "settings" to "键盘设置", "kaomoji" to "表情", "numbers" to "数字键盘", "language" to "中 / 英", "clipboard" to "剪切板", "modes" to "键盘选择", "floating" to "悬浮键盘", "onehand" to "单手模式", "handwriting" to "手写找字", "system" to "切换输入法", "dictation" to "语音输入")
    fun order(prefs:SharedPreferences):List<String> {
        // "camera" (拍照输入) is appended rather than inserted so an existing
        // 4-slot toolbar keeps its layout; it is one tap away in the tools panel
        // and can be pinned from 定制工具栏.
        val stored=prefs.getString("ime_toolbar_order","polish,translation,computer,settings,kaomoji,numbers,language,clipboard,modes,floating,onehand,handwriting,camera,system").orEmpty().split(',')
        return (stored.filter{labels.containsKey(it)}+labels.keys).distinct()
    }
    fun visible(prefs:SharedPreferences):List<String> {
        val hidden=prefs.getString("ime_toolbar_hidden","kaomoji,numbers,language,clipboard,modes,floating,onehand,handwriting,system,phrases,symbols").orEmpty().split(',').toSet()
        // Legacy hidden lists cannot mention a new tool. Do not fill a deliberately
        // empty slot until the user has saved a catalogue containing this id.
        val saved = prefs.getString("ime_toolbar_order", null).orEmpty().split(',')
        return order(prefs).filter { it !in hidden && (it != "dictation" || it in saved) }.take(MAX_VISIBLE)
    }

    /** Four physical slots; a removed middle tool stays empty instead of shifting. */
    fun slots(prefs: SharedPreferences): List<String?> {
        val legacy = visible(prefs)
        val saved = prefs.getString("ime_toolbar_slots", null)?.split(',')?.map { it.ifEmpty { null } }
        // An older editor may have subsequently changed order/hidden. Never revive stale slots.
        if (saved?.size == MAX_VISIBLE && saved.filterNotNull() == legacy) return saved
        return List(MAX_VISIBLE) { legacy.getOrNull(it) }
    }

    fun toggle(slots: List<String?>, id: String, show: Boolean): List<String?> {
        if (id !in labels || show == (id in slots)) return slots
        val index = slots.indexOf(if (show) null else id)
        return if (index < 0) slots else slots.toMutableList().apply { this[index] = if (show) id else null }
    }

    fun saveSlots(prefs: SharedPreferences, slots: List<String?>, catalogue: List<String> = order(prefs)) {
        val pinned = slots.filterNotNull()
        require(slots.size == MAX_VISIBLE && pinned.distinct() == pinned && pinned.all { it in labels })
        val rest = catalogue.filterNot { it in pinned }
        val ordered = if (catalogue.filter { it in pinned } == pinned) catalogue else pinned + rest
        prefs.edit().putString("ime_toolbar_slots", slots.joinToString(",") { it.orEmpty() })
            .putString("ime_toolbar_order", ordered.joinToString(","))
            .putString("ime_toolbar_hidden", rest.joinToString(",")).apply()
    }
}
