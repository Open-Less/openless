package com.openless.app

/** Read-only syllable continuations. No history, learned weights or user strings retained. */
internal object ImePinyinPrior {
    private val syllables = """
        a ai an ang ao e ei en eng er o ou
        ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu
        pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu
        ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu
        fa fan fang fei fen feng fo fou fu
        da dai dan dang dao de dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo
        ta tai tan tang tao te teng ti tian tiao tie ting tong tou tu tuan tui tun tuo
        na nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan nuo nv nve
        la lai lan lang lao le lei leng li lia lian liang liao lie lin ling liu long lou lu luan lun luo lv lve
        ga gai gan gang gao ge gei gen geng gong gou gu gua guai guan guang gui gun guo
        ka kai kan kang kao ke ken keng kong kou ku kua kuai kuan kuang kui kun kuo
        ha hai han hang hao he hei hen heng hong hou hu hua huai huan huang hui hun huo
        ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun
        qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun
        xi xia xian xiang xiao xie xin xing xiong xiu xu xuan xue xun
        zha zhai zhan zhang zhao zhe zhei zhen zheng zhi zhong zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo
        cha chai chan chang chao che chen cheng chi chong chou chu chua chuai chuan chuang chui chun chuo
        sha shai shan shang shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo
        ran rang rao re ren reng ri rong rou ru ruan rui run ruo
        za zai zan zang zao ze zei zen zeng zi zong zou zu zuan zui zun zuo
        ca cai can cang cao ce cen ceng ci cong cou cu cuan cui cun cuo
        sa sai san sang sao se sen seng si song sou su suan sui sun suo
        ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun wa wai wan wang wei wen weng wo wu
    """.trim().split(Regex("\\s+")).toSet()
    fun complete(part: String) = part in syllables

    private val next = buildMap<String, MutableSet<Char>> {
        for (word in syllables) for (i in word.indices) getOrPut(word.take(i)) { mutableSetOf() }.add(word[i])
    }
    /** A partial final syllable is one slot. Initials-only and mixed inputs
     * have no such parse and retain their decoder ordering. */
    fun readingBudget(raw: String): Int? {
        if (raw.length !in 1..16) return null
        val cost = IntArray(raw.length + 1) { Int.MAX_VALUE }
        cost[0] = 0
        for (i in raw.indices) if (cost[i] != Int.MAX_VALUE) {
            for (j in i + 1..minOf(i + 6, raw.length)) {
                val part = raw.substring(i, j)
                if (complete(part) || j == raw.length && part in next)
                    cost[j] = minOf(cost[j], cost[i] + 1)
            }
        }
        return cost.last().takeIf { it != Int.MAX_VALUE }
    }

    /** Display-only fallback when the bridge returns an unsegmented spelling.
     * A parse covering the whole input with complete syllables always wins
     * (fewest syllables, then longest left match); only when no such parse
     * exists may an unfinished edge syllable (a proper prefix of a real
     * syllable, e.g. the trailing "n" in "nihaon" or the leading "k" in
     * "ksi" before the complete "si") appear, and then only at either edge
     * alongside a complete syllable. So a boundary is shown exactly where a
     * real syllable starts/ends — never invented inside one, and a residual
     * parse such as "die r" never preempts the complete "di er". The raw
     * encoding is untouched; this only feeds display offsets in
     * [ImePinyinDisplay]. */
    fun segmented(raw: String, limit: Int = 128): String = segment(raw, limit, false)

    fun forDisplay(raw: String): String = segment(raw, 128, true)

    private fun segment(raw: String, limit: Int, display: Boolean): String {
        if (raw.length !in 2..limit || raw.any { it !in 'a'..'z' }) return raw
        val length = raw.length
        val cost = IntArray(length + 1)
        val ends = IntArray(length)
        val complete = BooleanArray(length + 1)
        // Two passes over the same arrays (no intermediate Pair/list state):
        // complete units only, then — only if that found nothing — complete
        // units plus a partial unit at either edge. Trying the j loop longest
        // first gives the longest-left match on a cost tie. A partial unit is
        // only ever accepted at i == 0 or j == length, so it cannot land in
        // the interior of the accepted parse.
        fun parse(allowPartialEdge: Boolean): Boolean {
            cost.fill(length + 1)
            ends.fill(0)
            complete.fill(false)
            cost[length] = 0
            for (i in length - 1 downTo 0) {
                for (j in minOf(i + 6, length) downTo i + 1) {
                    val whole = raw.substring(i, j) in syllables
                    if (!whole && !(allowPartialEdge &&
                            (i == 0 || j == length) && raw.substring(i, j) in next)) continue
                    if (cost[j] > length) continue
                    val candidate = cost[j] + 1
                    val candidateComplete = whole || complete[j]
                    if (candidate < cost[i] ||
                        (candidate == cost[i] && candidateComplete && !complete[i])
                    ) {
                        // Prefer a parse containing a complete syllable; a
                        // partial unit alone ("ks") must not invent a boundary.
                        if (!candidateComplete && j < length) continue
                        cost[i] = candidate
                        ends[i] = j
                        complete[i] = candidateComplete
                    }
                }
            }
            return ends[0] != 0 && complete[0]
        }
        if (!parse(allowPartialEdge = false) && !(display && parse(allowPartialEdge = true))) return raw
        return buildString {
            var i = 0
            while (i < raw.length) {
                if (i > 0) append(' ')
                val j = ends[i]
                append(raw, i, j)
                i = j
            }
        }
    }

    fun after(raw: String): Set<Char> {
        val part = raw.substringAfterLast('\'')
        if (part.length !in 1..64) return emptySet()
        val reachable = BooleanArray(part.length + 1); reachable[0] = true
        for (i in part.indices) if (reachable[i]) {
            if (part.length - i <= 6) next[part.substring(i)]?.let { return it }
            for (j in i+1..minOf(i+6, part.length)) if (part.substring(i,j) in syllables) reachable[j] = true
        }
        return emptySet()
    }
}

internal class ImeGlideBuffer {
    private val points = FloatArray(512)
    private var count = 0
    private var firstKey = '\u0000'
    private var lastKey = '\u0000'
    private var crossedKey = false
    // A jittering tap can accumulate arbitrary path length on a key boundary.
    private var reachSquared = 0f
    val isGlide: Boolean get() = crossedKey && reachSquared >= .11f * .11f

    fun add(x: Float, y: Float, key: Char = '\u0000') {
        if (count == 0) firstKey = key else {
            val dx = x - points[(count-1)*2]
            val dy = y - points[(count-1)*2+1]
            val step = kotlin.math.sqrt(dx*dx + dy*dy)
            if (step < .003f && key == lastKey) return
            if (key != firstKey) {
                crossedKey = true
                val dx0 = x - points[0]; val dy0 = y - points[1]
                reachSquared = maxOf(reachSquared, dx0 * dx0 + dy0 * dy0)
            }
        }
        if (count == 256) {
            // Keep the start and decimate, rather than dropping an entire slow stroke.
            for (i in 1 until 128) {
                points[i*2] = points[i*4]; points[i*2+1] = points[i*4+1]
            }
            count = 128
        }
        lastKey = key
        points[count*2] = x; points[count*2+1] = y; count++
    }
    inline fun forEachPoint(draw: (Int, Float, Float) -> Unit) {
        for (i in 0 until count) draw(i, points[i*2], points[i*2+1])
    }
    fun finish() = List(count) { points[it*2] to points[it*2+1] }
}
