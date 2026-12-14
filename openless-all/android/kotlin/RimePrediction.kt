package com.openless.app

internal object RimePrediction {
    private const val CONTEXT_LENGTH = 8
    private val common = mapOf(
        "你好" to listOf("请问", "世界", "很高兴认识你", "有什么事"),
        "大家好" to listOf("我是", "今天", "欢迎"), "早上" to listOf("好", "起来", "出发"),
        "今天" to listOf("晚上", "下午", "上午", "天气", "有空吗"),
        "明天" to listOf("早上", "上午", "下午", "晚上", "见"),
        "昨天" to listOf("晚上", "下午", "上午"), "晚上" to listOf("一起", "吃饭", "几点", "见"),
        "周末" to listOf("愉快", "有空吗", "一起"), "天气" to listOf("不错", "很好", "预报"),
        "谢谢" to listOf("你", "大家", "您的支持", "帮忙"), "感谢" to listOf("大家", "支持", "您的理解"),
        "辛苦" to listOf("了", "大家了", "你了"), "好的" to listOf("谢谢", "收到", "没问题"),
        "收到" to listOf("谢谢", "消息", "回复"), "没关系" to listOf("下次", "不用担心"),
        "请问" to listOf("一下", "您是", "有没有", "可以"), "麻烦" to listOf("你了", "帮忙", "您"),
        "帮忙" to listOf("看看", "确认一下", "处理一下"), "可以" to listOf("吗", "的", "一起", "帮我"),
        "我们" to listOf("一起", "明天", "现在", "可以"), "你们" to listOf("好", "先去", "一起"),
        "现在" to listOf("可以", "有空吗", "开始", "就去"), "已经" to listOf("收到", "完成", "到了"),
        "我想" to listOf("问一下", "知道", "去", "看看"), "我在" to listOf("路上", "公司", "家里"),
        "马上" to listOf("到", "回来", "出发", "处理"), "回头" to listOf("见", "再说", "联系"),
        "一起" to listOf("吃饭", "出去", "看看", "加油"), "什么时候" to listOf("回来", "开始", "有空"),
        "工作" to listOf("顺利", "时间", "安排", "计划"), "会议" to listOf("时间", "纪要", "安排"),
        "项目" to listOf("进度", "经理", "计划"), "解决" to listOf("问题", "方案", "办法"),
        "注意" to listOf("安全", "休息", "身体"), "生日" to listOf("快乐", "礼物"),
        "新年" to listOf("快乐", "好"), "祝你" to listOf("生日快乐", "工作顺利", "一路顺风"),
        "中国" to listOf("人民", "银行", "移动", "经济"), "北京" to listOf("时间", "大学", "市"),
        "人工" to listOf("智能", "客服"), "输入" to listOf("法", "内容", "文字")
    )
    private val han = Regex("[一-鿿]{1,8}")
    fun word(text: String) = han.matches(text)

    // Use the longest matching suffix; never store the editor's surrounding text.
    fun history(before: String, picks: (String) -> List<Pair<String, Double>>): List<Pair<String, Double>> {
        for (length in minOf(before.length, CONTEXT_LENGTH) downTo 1) {
            val key = before.takeLast(length)
            if (word(key)) picks(key).takeIf { it.isNotEmpty() }?.let { return it }
        }
        return emptyList()
    }

    fun contextKey(before: String): String? = (minOf(before.length, CONTEXT_LENGTH) downTo 1)
        .firstNotNullOfOrNull { before.takeLast(it).takeIf(common::containsKey) }
    fun continuations(key: String) = common[key].orEmpty()

    fun next(before: String, actor: List<String>, rime: List<String>,
             personal: List<Pair<String, Double>> = emptyList()): List<String> {
        if (before.lastOrNull() !in '一'..'鿿') return (rime + actor).filter { it.isNotBlank() }.distinct().take(6)
        val local = contextKey(before)?.let(::continuations).orEmpty()
        val scores = linkedMapOf<String, Double>()
        fun add(value: String, score: Double) {
            if (!word(value) || (value.length == 1 && value !in local) || !score.isFinite()) return
            scores[value] = (scores[value] ?: 0.0) + score
        }
        local.forEachIndexed { i, word -> add(word, 95.0 - i * 12) }
        // The actor reranks our dictionary; it is not an independent vote for the same list.
        actor.distinct().take(12).forEachIndexed { i, word ->
            add(word, if (word in local) (local.indexOf(word) - i) * 10.0 else 72.0 - i * 5)
        }
        rime.distinct().take(16).forEachIndexed { i, word -> add(word, 68.0 - i * 4) }
        personal.forEach { (word, score) -> if (score > 0) add(word, score.coerceAtMost(240.0)) }
        return scores.keys.sortedByDescending { scores[it] }.take(6)
    }

    fun append(context: String, committed: String): String {
        val text = context + committed
        val count = text.codePointCount(0, text.length)
        return text.substring(text.offsetByCodePoints(0, (count - CONTEXT_LENGTH).coerceAtLeast(0)))
    }

    fun rank(rows: List<String>, context: String): List<String> {
        if (rows.size < 3 || context.isEmpty()) return rows
        val predictions = runCatching {
            val values = OpenLessRime.request("predict", "", context).getJSONArray("candidates")
            (0 until values.length()).associate { values.getString(it) to it }
        }.getOrDefault(emptyMap())
        return promote(rows, predictions)
    }

    fun promote(rows: List<String>, predictions: Map<String, Int>): List<String> {
        if (predictions.isEmpty()) return rows
        return rows.take(1) + rows.drop(1).sortedBy { predictions[it] ?: Int.MAX_VALUE }
    }
}
