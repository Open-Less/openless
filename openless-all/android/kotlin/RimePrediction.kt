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

    /** Bounded context tail that never splits a surrogate pair. */
    fun tail(context: String, limit: Int = CONTEXT_LENGTH): String {
        val count = context.codePointCount(0, context.length)
        if (count <= limit) return context
        return context.substring(context.offsetByCodePoints(0, count - limit))
    }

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
        // Structural grammar continuations fill the slots the lexical layers left
        // empty. Single characters such as 「的/地/得」 are legitimate here, but a
        // word a stronger layer already scored is never counted twice.
        structural(before).forEach { (_, text, score) -> if (text !in scores) scores[text] = score }
        return scores.keys.sortedByDescending { scores[it] }.take(6)
    }

    fun append(context: String, committed: String): String {
        val text = context + committed
        val count = text.codePointCount(0, text.length)
        return text.substring(text.offsetByCodePoints(0, (count - CONTEXT_LENGTH).coerceAtLeast(0)))
    }

    // ---------------------------------------------------------------------
    // Structural next-word model.
    //
    // Curated bigrams answer "what word usually follows this exact phrase". A
    // structural layer answers "what does this *grammar* expect next": the
    // distinct 的/地/得 particles, common verb-object tails and subject-predicate
    // function words. It is intentionally weaker than curated, personal or model
    // evidence, so it only ever fills slots those layers left empty.
    // ---------------------------------------------------------------------

    /** 副词: 后面接动词或形容词，用「地」。 */
    private val adverbs = listOf(
        "非常", "特别", "十分", "更加", "逐渐", "认真", "仔细", "努力", "安静",
        "顺利", "积极", "主动", "快速", "慢慢", "轻轻", "大声", "耐心", "严格"
    )
    /** 形容词: 后面接名词，用「的」。 */
    private val attributives = listOf(
        "漂亮", "干净", "重要", "简单", "复杂", "方便", "新鲜", "可爱", "清楚", "准确",
        "完整", "庞大", "稳定"
    )
    /** 动词: 后面接程度或结果补语，用「得」。 */
    private val complementVerbs = setOf("跑", "写", "说", "做", "长", "唱", "跳", "睡", "吃", "干", "玩", "走", "飞", "学")
    private val verbObjects = linkedMapOf(
        "吃" to listOf("饭", "东西", "午饭", "早饭", "晚饭"),
        "喝" to listOf("水", "咖啡", "茶"),
        "写" to listOf("代码", "文档", "报告", "邮件"),
        "看" to listOf("一下", "起来", "到"),
        "说" to listOf("一下", "清楚", "完"),
        "做" to listOf("什么", "一下", "好"),
        "去" to listOf("一下", "看看", "公司"),
        "来" to listOf("了", "一下", "看看"),
        "回" to listOf("来", "去", "家"),
        "开" to listOf("始", "会"),
        "发" to listOf("现", "送", "布"),
        "安排" to listOf("一下", "好", "时间"),
        "确认" to listOf("一下", "好"),
        "处理" to listOf("一下", "完", "好"),
        "完成" to listOf("任务", "工作"),
        "检查" to listOf("一下", "完"),
        "更新" to listOf("一下", "完"),
        "开始" to listOf("工作", "学习"),
        "需要" to listOf("时间", "确认", "处理"),
        "应该" to listOf("可以", "没问题")
    )
    private val suffixWords = mapOf(
        '我' to listOf("们", "想", "觉得"),
        '你' to listOf("们", "好", "觉得"),
        '他' to listOf("们", "说", "觉得"),
        '她' to listOf("们", "说", "觉得"),
        '它' to listOf("们", "的"),
        '不' to listOf("用", "好意思", "知道", "过"),
        '没' to listOf("有", "问题", "关系", "时间"),
        '很' to listOf("好", "重要", "开心", "快"),
        '太' to listOf("好", "快", "贵", "多"),
        '有' to listOf("点", "些", "空", "问题", "时间"),
        '要' to listOf("不要", "一起", "注意", "尽快"),
        '会' to listOf("不会", "继续", "尽快"),
        '在' to listOf("哪", "这里", "那边", "一起"),
        '就' to listOf("可以", "这样", "好"),
        '都' to listOf("可以", "好", "行"),
        '还' to listOf("有", "是", "没"),
        '能' to listOf("不能", "帮", "尽快"),
        '请' to listOf("问", "稍等", "确认", "查看"),
        '把' to listOf("它", "这个", "文件", "事情"),
        '对' to listOf("不起", "于", "方"),
        '了' to listOf("吗", "呢", "吧"),
        '和' to listOf("我", "你", "他"),
        '给' to listOf("我", "你", "大家"),
        '让' to listOf("我", "他", "大家"),
        '是' to listOf("的", "不是", "什么"),
        '的' to listOf("话", "时候", "事", "地方"),
        '着' to listOf("呢", "吧")
    )

    private val complementChars = complementVerbs
    // Longest key first, materialized once: structural() runs on the key hot path.
    private val verbObjectOrder = verbObjects.entries.sortedByDescending { it.key.length }

    private fun particle(before: String): Pair<String, String>? {
        adverbs.firstOrNull { before.endsWith(it) }?.let { return it to "地" }
        attributives.firstOrNull { before.endsWith(it) }?.let { return it to "的" }
        // A single character is not enough evidence for a complement: 「跑」 alone is
        // usually followed by a subject change, not 「得」.
        if (before.length >= 2) {
            val last = before.takeLast(1)
            if (last in complementChars) return last to "得"
        }
        return null
    }

    /**
     * Structural continuations as (matched tail, next word, weight). Deterministic and
     * local: no session, no IPC. Weights stay below curated (95), actor (72) and rime
     * (68) evidence so a genuine bigram always wins.
     */
    fun structural(before: String): List<Triple<String, String, Double>> {
        if (before.isEmpty() || before.lastOrNull() !in '一'..'鿿') return emptyList()
        val out = mutableListOf<Triple<String, String, Double>>()
        fun emit(left: String, words: List<String>, base: Double) {
            words.forEachIndexed { index, text ->
                if (word(text)) out.add(Triple(left, text, base - index * 4.0))
            }
        }
        particle(before)?.let { (left, suffix) -> emit(left, listOf(suffix), 62.0) }
        // Longest matching verb-object / adjective key wins; shorter keys would be noise.
        verbObjectOrder.firstOrNull { before.endsWith(it.key) }?.let { emit(it.key, it.value, 54.0) }
        suffixWords[before.last()]?.let { emit(before.last().toString(), it, 48.0) }
        return out
    }

    /** Predictions for a committed context, as a word -> native rank table. */
    fun predictionTable(context: String): Map<String, Int> {
        if (context.isEmpty()) return emptyMap()
        val values = OpenLessRime.request("predict", "", context).getJSONArray("candidates")
        return (0 until values.length()).associate { values.getString(it) to it }
    }

    fun rank(rows: List<String>, context: String): List<String> {
        if (rows.size < 3 || context.isEmpty()) return rows
        val predictions = runCatching { predictionTable(context) }.getOrDefault(emptyMap())
        return promote(rows, predictions)
    }

    fun promote(rows: List<String>, predictions: Map<String, Int>): List<String> {
        if (predictions.isEmpty()) return rows
        return rows.take(1) + rows.drop(1).sortedBy { predictions[it] ?: Int.MAX_VALUE }
    }
}
