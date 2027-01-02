package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.StateListDrawable
import android.util.TypedValue
import android.view.Gravity
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView

// Keep less frequent categories accessible by scrolling past the seven phone tabs.
private val symbolGroups = listOf(
    "常用" to "× + ， [ ] _ } { ` ' 。 ？ ！ 、 … …… — ; | % - ÷ = 【 】 《 》 # $ & · 「 」 < > ^ * @ ~ € £ ¥ © ® ™ ° ‰ • § ¶ √ ∞ ≈ ≠ ± → ← ↑ ↓ ★ ☆ ✓ ♥ ♡".split(' '),
    "中文" to "， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～ ﹗ ﹖ 〔 〕 〈 〉 ｛ ｝ ［ ］ ﹙ ﹚ ﹛ ﹜ ＠ ＃ ＆ ＊ ％ ＋ － ＝ ＿ ￥".split(' '),
    "英文" to ", . / ; : ? ! ' \" ` ~ @ # $ % & * _ - \\ | ( ) [ ] { } > < = + ^ € £ ¥ © ® ™ • … – — ±".split(' '),
    "网络" to "@ # $ % & * + - = _ / \\ | ~ < > ( ) [ ] { } ; : ' \" ? ! € ¢ £ ¥ § ® © ™ ° • …".split(' '),
    "特殊" to "◇ ◆ □ ■ ○ ● △ ▲ ▽ ▼ ☆ ★ ♡ ♥ ♤ ♠ ♧ ♣ √ × ÷ ± § ¶ ※ ° ′ ″ ◉ ◐ ◑ ▣ ▪ ▫ ◀ ▶ ◁ ▷ ◈ ♢ ♦ ♨ ♫ ♬ ☀ ☁ ☂ ☃ ✦ ✧ ✩ ✪ ✫ ✬".split(' '),
    "数学" to "+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ % ∠ ∟ ≒ ≡ ≪ ≫ ⊕ ⊗ ⊙ ∙ ∴ ∵ ∷ ⊥ ∥ ∩ ∪ ⊂ ⊃ ⊆ ⊇ ∈ ∉ ∧ ∨ ¬ ∀ ∃ ∇ ∮".split(' '),
    "序号" to "① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨ ⑩ ⑪ ⑫ ⑬ ⑭ ⑮ ⑯ ⑰ ⑱ ⑲ ⑳ ⑴ ⑵ ⑶ ⑷ ⑸ ⑹ ⑺ ⑻ ⑼ ⑽ ⑾ ⑿ ⒀ ⒁ ⒂ ⒃ ⒄ ⒅ ⒆ ⒇ ⒈ ⒉ ⒊ ⒋ ⒌ ⒍ ⒎ ⒏ ⒐ ⒑ Ⅰ Ⅱ Ⅲ Ⅳ Ⅴ Ⅵ Ⅶ Ⅷ Ⅸ Ⅹ Ⅺ Ⅻ ⅰ ⅱ ⅲ ⅳ ⅴ ⅵ ⅶ ⅷ ⅸ ⅹ ⅺ ⅻ 一 二 三 四 五 六 七 八 九 十".split(' '),
    "括号" to "（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < > « » ｛ ｝ ［ ］ 〘 〙 〚 〛 ﴾ ﴿ ︵ ︶ ︷ ︸ ︹ ︺ ︻ ︼ ︽ ︾ ﹃ ﹄".split(' '),
    "货币" to "¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿ ﷼ ₨ ₣ ₤ ₥ ₧ ₪ ₯ ₰ ₳ ₼ ₾ ৳ ៛".split(' '),
    "拼音" to "ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê â ǹ ń ň Ā Á Ǎ À Ē É Ě È Ī Í Ǐ Ì Ō Ó Ǒ Ò Ū Ú Ǔ Ù Ǖ Ǘ Ǚ Ǜ Ü".split(' '),
    "日文" to "あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の は ひ ふ へ ほ ま み む め も や ゆ よ ら り る れ ろ わ を ん ア イ ウ エ オ カ キ ク ケ コ サ シ ス セ ソ タ チ ツ テ ト ナ ニ ヌ ネ ノ ハ ヒ フ ヘ ホ マ ミ ム メ モ ヤ ユ ヨ ラ リ ル レ ロ ワ ヲ ン ぁ ぃ ぅ ぇ ぉ っ ゃ ゅ ょ ゎ ァ ィ ゥ ェ ォ ッ ャ ュ ョ".split(' '),
    "希腊" to "α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ τ υ φ χ ψ ω Α Β Γ Δ Ε Ζ Η Θ Ι Κ Λ Μ Ν Ξ Ο Π Ρ Σ Τ Υ Φ Χ Ψ Ω ς".split(' '),
)

internal class ImeSymbolMorePanel(
    context: Context,
    private val palette: ImePalette,
    private val onSymbol: (String) -> Boolean,
    private val onBack: () -> Unit,
    recent: List<String> = emptyList(),
) : LinearLayout(context) {
    private val common = (recent + symbolGroups.first().second).distinct()
    private fun itemsForGroup() = if (group == 0) common else symbolGroups[group].second
    private var group = 0
    private var page = 0
    private var locked = false
    private val tabs = LinearLayout(context)
    private val cells = mutableListOf<TextView>()
    private val rail = mutableListOf<TextView>()

    init {
        orientation = VERTICAL
        tag = "ime-symbol-more"
        isClickable = true
        setBackgroundColor(palette.separator)
        val scroll = object : HorizontalScrollView(context) {
            override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                val width = MeasureSpec.getSize(widthMeasureSpec)
                val minimum = (44 * resources.displayMetrics.density).toInt()
                for (i in symbolGroups.indices) {
                    val tab = tabs.getChildAt(i)
                    val target = maxOf(minimum, width * (i + 1) / 7 - width * i / 7)
                    if (tab.layoutParams.width != target) {
                        tab.layoutParams.width = target
                        tab.forceLayout()
                        tabs.forceLayout()
                    }
                }
                super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            }
        }.apply {
            isHorizontalScrollBarEnabled = false
            addView(tabs, android.widget.FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        symbolGroups.forEachIndexed { index, (name, _) ->
            tabs.addView(button(name, "ime-symbol-tab-$name") {
                group = index
                page = 0
                refresh()
            }.apply { contentDescription = "符号分类：$name" }, LayoutParams(1, LayoutParams.MATCH_PARENT))
        }
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, 0, 130f).apply { bottomMargin = 1 })
        repeat(4) { row ->
            val line = LinearLayout(context)
            repeat(4) { col ->
                val index = row * 4 + col
                val cell = button("", "ime-symbol-cell-$index") {
                    val value = itemsForGroup().getOrNull(page * 16 + index)
                    if (value != null && onSymbol(value) && !locked) onBack()
                }
                cells.add(cell)
                line.addView(cell, LayoutParams(0, LayoutParams.MATCH_PARENT, 222f).apply { rightMargin = 1 })
            }
            val control = button(if (row == 3) "返回" else "", "ime-symbol-rail-$row", row) {
                when (row) {
                    0 -> locked = !locked
                    1 -> if (page > 0) page--
                    2 -> if ((page + 1) * 16 < itemsForGroup().size) page++
                    3 -> onBack()
                }
                refresh()
            }
            rail.add(control)
            line.addView(control, LayoutParams(0, LayoutParams.MATCH_PARENT, 192f))
            addView(line, LayoutParams(LayoutParams.MATCH_PARENT, 0, 180f).apply { if (row < 3) bottomMargin = 1 })
        }
        refresh()
    }

    private fun refresh() {
        for (i in symbolGroups.indices) {
            val tab = tabs.getChildAt(i) as TextView
            tab.isSelected = i == group
            tab.setTextColor(if (tab.isSelected) palette.accent else palette.secondaryText)
        }
        val items = itemsForGroup()
        cells.forEachIndexed { index, cell ->
            val value = items.getOrNull(page * 16 + index)
            cell.text = value.orEmpty()
            cell.isEnabled = value != null
            cell.importantForAccessibility = if (value == null) IMPORTANT_FOR_ACCESSIBILITY_NO else IMPORTANT_FOR_ACCESSIBILITY_YES
        }
        rail[0].contentDescription = if (locked) "解锁符号面板" else "锁定符号面板"
        rail[0].invalidate()
        rail[1].contentDescription = "上一页"
        rail[2].contentDescription = "下一页"
        rail[1].isEnabled = page > 0
        rail[2].isEnabled = (page + 1) * 16 < items.size
        rail.forEach { it.alpha = if (it.isEnabled) 1f else .4f }
    }

    private fun button(label: String, id: String, icon: Int = -1, action: () -> Unit): TextView =
        object : TextView(context) {
            private val iconPaint = Paint(Paint.ANTI_ALIAS_FLAG)
            override fun onDraw(canvas: Canvas) {
                if (icon !in 0..2) return super.onDraw(canvas)
                val scale = minOf(width, height) / 180f
                canvas.save()
                canvas.translate(scrollX + width / 2f, scrollY + height / 2f)
                canvas.scale(scale, if (icon == 2) -scale else scale)
                val pen = iconPaint
                pen.color = if (icon == 0 && locked) palette.accent else palette.text
                pen.style = Paint.Style.STROKE
                pen.strokeWidth = 4.5f
                pen.strokeCap = Paint.Cap.ROUND
                if (icon == 0) {
                    canvas.drawRoundRect(-20f, -6f, 20f, 27f, 6f, 6f, pen)
                    val x = if (locked) 0f else -20f
                    canvas.drawArc(x - 10f, -30f, x + 10f, -10f, 180f, 180f, false, pen)
                    canvas.drawLine(x - 10f, -20f, x - 10f, if (locked) -6f else -12f, pen)
                    canvas.drawLine(x + 10f, -20f, x + 10f, -6f, pen)
                    pen.style = Paint.Style.FILL
                    canvas.drawCircle(0f, 10f, 6f, pen)
                } else {
                    canvas.drawLine(0f, -28f, 0f, 28f, pen)
                    canvas.drawLine(-24f, -4f, 0f, -28f, pen)
                    canvas.drawLine(24f, -4f, 0f, -28f, pen)
                }
                canvas.restore()
            }
        }.apply {
            tag = id
            text = label
            gravity = Gravity.CENTER
            setSingleLine()
            setTextSize(TypedValue.COMPLEX_UNIT_DIP, 18f)
            setTextColor(palette.text)
            val normal = if (icon < 0) palette.key else if (palette.dark) palette.auxiliary else 0xFFF3F4F6.toInt()
            background = StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_pressed), ColorDrawable(palette.pressed))
                addState(intArrayOf(), ColorDrawable(normal))
            }
            setOnClickListener { action() }
        }
}
