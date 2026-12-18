package com.openless.app

import android.content.SharedPreferences

internal object ImeToolbarConfig {
    const val MAX_VISIBLE = 4
    // Voice has a dedicated entry and gesture. Filtering by labels also retires old saved slots.
    val tools = linkedMapOf("camera" to "拍照输入", "kaomoji" to "表情", "resize" to "键盘大小与位置", "modes" to "键盘选择", "customize" to "定制工具栏", "clipboard" to "剪切板", "translation" to "翻译", "polish" to "润色", "computer" to "输入到电脑", "floating" to "悬浮键盘", "onehand" to "单手模式", "system" to "切换输入法")
    val labels = linkedMapOf("camera" to "拍照输入", "symbols" to "常用符号", "polish" to "润色", "translation" to "翻译", "computer" to "输入到电脑", "settings" to "键盘设置", "kaomoji" to "表情", "numbers" to "数字键盘", "language" to "中 / 英", "clipboard" to "剪切板", "modes" to "键盘选择", "floating" to "悬浮键盘", "onehand" to "单手模式", "handwriting" to "手写找字", "system" to "切换输入法")
    fun order(prefs:SharedPreferences):List<String> {
        // "camera" (拍照输入) is appended rather than inserted so an existing
        // 4-slot toolbar keeps its layout; it is one tap away in the tools panel
        // and can be pinned from 定制工具栏.
        val stored=prefs.getString("ime_toolbar_order","polish,translation,computer,settings,kaomoji,numbers,language,clipboard,modes,floating,onehand,handwriting,camera,system").orEmpty().split(',')
        return (stored.filter{labels.containsKey(it)}+labels.keys).distinct()
    }
    fun visible(prefs:SharedPreferences):List<String> {
        val hidden=prefs.getString("ime_toolbar_hidden","kaomoji,numbers,language,clipboard,modes,floating,onehand,handwriting,system,phrases,symbols").orEmpty().split(',').toSet()
        return order(prefs).filter{it !in hidden}.take(MAX_VISIBLE)
    }
}
