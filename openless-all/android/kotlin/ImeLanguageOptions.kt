package com.openless.app

import android.content.Context
import android.content.SharedPreferences

internal fun Context.imeOptions(): SharedPreferences = getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)

internal data class ImeModelLayers(val l2: Boolean, val l3: Boolean) {
    companion object {
        const val LIGHT = "ime_model_l2"
        const val GENERATE = "ime_model_l3"
        fun read(prefs: SharedPreferences) = ImeModelLayers(prefs.getBoolean(LIGHT, true), prefs.getBoolean(GENERATE, false))
    }

    // Greedy two-step generation over the local conditional word model. Never auto-commit.
    fun predict(before: String, next: (String) -> List<String>): List<String> {
        if (!l2 && !l3) return emptyList()
        val first = next(before)
        val base = if (l2) first else emptyList()
        if (!l3) return base
        val seed = first.firstOrNull(RimePrediction::word) ?: return base
        val tail = runCatching { next(RimePrediction.append(before, seed)) }.getOrNull()
            ?.firstOrNull { it != seed && RimePrediction.word(it) } ?: return base
        return (base.take(1) + (seed + tail) + base.drop(1)).distinct()
    }
}

internal object ImeLocalTerms {
    const val CUSTOM = "ime_local_terms"
    const val HOT = "ime_local_hot_terms"
    data class Pack(val key: String, val zh: String, val en: String, val words: Map<String, String>)
    val packs = listOf(
        Pack("ime_terms_it", "IT", "IT", mapOf("yunjisuan" to "云计算", "shujuku" to "数据库", "bianyiqi" to "编译器", "fenbushi" to "分布式", "shenjingwangluo" to "神经网络")),
        Pack("ime_terms_medical", "医学", "Medicine", mapOf("xindiantu" to "心电图", "hecigongzhen" to "核磁共振", "yidaosu" to "胰岛素", "gaoxueya" to "高血压", "linchuang" to "临床")),
        Pack("ime_terms_law", "法律", "Law", mapOf("minfadian" to "民法典", "susong" to "诉讼", "zhongcai" to "仲裁", "weiyuejin" to "违约金", "susongshixiao" to "诉讼时效")),
        Pack("ime_terms_finance", "财经", "Finance", mapOf("zichanfuzhaibiao" to "资产负债表", "xianjinliu" to "现金流", "shiyinglv" to "市盈率", "zhaiquan" to "债券", "liudongxing" to "流动性"))
    )
    private val entry = Regex("([a-z]{1,64})[ \\t]+([\\p{IsHan}]{1,24})")
    fun parse(text: String): Set<String> {
        require(text.length <= 32768)
        val rows = text.lineSequence().map(String::trim).filter(String::isNotEmpty).map { line ->
            val (code, word) = requireNotNull(entry.matchEntire(line)).destructured
            "$code\t$word"
        }.toSet()
        require(rows.size <= 500)
        return rows
    }

    fun merge(prefs: SharedPreferences, input: String, native: List<String>): List<String> {
        val code = input.replace("'", "")
        if (code.isEmpty()) return native
        val terms = sequenceOf(CUSTOM, HOT).flatMap { prefs.getStringSet(it, emptySet()).orEmpty().asSequence() }
            .filter { it.startsWith("$code\t") }.map { it.substringAfter('\t') }.sorted().take(5).toMutableList()
        packs.forEach { pack -> if (prefs.getBoolean(pack.key, false)) pack.words[code]?.let(terms::add) }
        if (terms.isEmpty()) return native
        val promoted = terms.distinct().filterNot { it == native.firstOrNull() }
        // Local terms append at the tail; the final menu is then ordered
        // strictly long-to-short by the caller, so a short custom term
        // never lands ahead of a longer native phrase.
        return native + promoted.filterNot { it in native }
    }
}
