package com.openless.app

import android.content.SharedPreferences

internal object ImeToolbarConfig {
    val labels=linkedMapOf("system" to "🌐 系统输入法","kaomoji" to "☺ 颜文字","voice" to "🎙 语音键盘","settings" to "⚙ 键盘设置","numbers" to "123 数字","language" to "中/EN")
    fun order(prefs:SharedPreferences):List<String> {
        val stored=prefs.getString("ime_toolbar_order","system,kaomoji,voice,settings,numbers,language").orEmpty().split(',')
        return (stored.filter{labels.containsKey(it)}+labels.keys).distinct()
    }
    fun visible(prefs:SharedPreferences):List<String> {
        val hidden=prefs.getString("ime_toolbar_hidden","voice,settings,numbers,language").orEmpty().split(',').toSet()
        return order(prefs).filter{it !in hidden}
    }
}
