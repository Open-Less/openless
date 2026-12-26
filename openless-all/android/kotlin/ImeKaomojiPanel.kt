package com.openless.app

import android.content.Context
import android.view.Gravity
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** A separate native panel, not Unicode Emoji suggestions. Recent selections are bounded. */
internal class ImeKaomojiPanel(
    context: Context, private val palette: ImePalette, private val insert: (String) -> Boolean,
    close: () -> Unit, showBack: Boolean = true, onBackspace: (() -> Unit)? = null,
    private val allowHistory: () -> Boolean = { true },
) : LinearLayout(context) {
    private val prefs by lazy { context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE) }
    private val historyAtOpen = allowHistory()
    private fun historyAllowed() = historyAtOpen && allowHistory()
    private val emoji = linkedMapOf(
        "常用" to listOf("😀", "🥹", "😊", "😉", "😘", "😝", "🤓", "😎", "😅", "😌", "🥰", "😂", "😇", "😍", "🤪", "🥸", "🤣", "🙂", "😋", "🤩", "😭", "😳", "🥳", "❤️", "👍", "🙏", "🎉", "🌹", "☀️", "🍰", "⚽", "🚩", "🤗", "😚", "😜", "🤔", "😢", "😮", "😛", "🥲"),
        "手势" to listOf("👍", "👎", "👏", "🙌", "🙏", "🤝", "👌", "✌️", "👋", "🤟", "🤙", "💪", "✊", "👊", "👉", "👈"),
        "爱心" to listOf("❤️", "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍", "💔", "💕", "💞", "💓", "💗", "💖", "💘", "💝"),
        "自然" to listOf("🐶", "🐱", "🐼", "🐰", "🐻", "🐯", "🦊", "🐵", "🌹", "🌻", "🌱", "🍀", "☀️", "🌙", "⭐", "🌈"),
        "美食" to listOf("🍎", "🍊", "🍉", "🍓", "🍒", "🍇", "🍑", "🍍", "🍚", "🍜", "🥟", "🍔", "🍕", "🍰", "☕", "🍻"),
    )
    // Exact duplicates within one category are dropped (order kept). Entries
    // that differ only by skin-tone modifier (U+1F3FB..U+1F3FF), variation
    // selector (U+FE0F/U+FE0E) or category are NOT exact duplicates and stay:
    // distinct() on the raw strings is exactly this, so no normalisation.
    private val dedupedEmoji: Map<String, List<String>> =
        emoji.mapValues { (_, values) -> dedupeEmojiCategory(values) }
    private val groups = dedupedEmoji + linkedMapOf(
        "开心" to listOf("(＾▽＾)", "(*^▽^*)", "(≧▽≦)", "ヽ(・∀・)ﾉ", "(⌒‿⌒)", "(✧∀✧)", "(*≧ω≦*)", "(o´▽`o)"),
        "卖萌" to listOf("(｡･ω･｡)", "(=^･ω･^=)", "(๑•̀ㅂ•́)و✧", "(づ｡◕‿‿◕｡)づ", "(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "(・ω<)", "(◕‿◕)", "ʕ•ᴥ•ʔ"),
        "无奈" to listOf("╮(￣▽￣)╭", "┐(￣ヘ￣)┌", "(；一_一)", "(￣ω￣;)", "(눈_눈)", "(¬_¬)", "(；￣Д￣)", "(ー_ー)"),
        "惊讶" to listOf("Σ(°ロ°)", "(⊙_⊙)", "Σ(ﾟДﾟ)", "(°ロ°) !", "(O_O;)", "(・_・ヾ", "(ﾟοﾟ人))", "(⊙ω⊙)"),
        "庆祝" to listOf("ヽ(*・ω・)ﾉ", "٩(◕‿◕｡)۶", "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "☆*:.｡.o(≧▽≦)o.｡.:*☆", "＼(＾▽＾)／", "(ﾉ´ヮ`)ﾉ*: ･ﾟ", "(*・ω・)ﾉ", "(＾▽＾)っ♪")
    )
    private val values = LinearLayout(context).apply { orientation = VERTICAL }
    private val emojiValues = emoji.values.flatten().toSet()
    private val known = groups.values.flatten().toSet()
    private val scroll = ScrollView(context).apply { isVerticalScrollBarEnabled = false; addView(values) }
    private val tabs = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
    private val header = LinearLayout(context)

    private fun button(label: String, description: String, action: () -> Unit) = TextView(context).apply {
        text = label; contentDescription = description; gravity = Gravity.CENTER
        textSize = 14f; setTextColor(palette.secondaryText); isFocusable = true
        setOnClickListener { action() }
    }

    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        setPadding(dp(16), 0, dp(16), dp(4))
        addView(header, LayoutParams(LayoutParams.MATCH_PARENT, dp(36)))
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        val bar = LinearLayout(context)
        if (showBack) bar.addView(button("←", "返回", close).apply {
            textSize = 23f; setTextColor(android.graphics.Color.WHITE)
            background = android.graphics.drawable.GradientDrawable().apply { cornerRadius = dp(7).toFloat(); setColor(palette.accent) }
        }, LayoutParams(dp(44), LayoutParams.MATCH_PARENT))
        for (category in listOfNotNull("最近".takeIf { historyAtOpen }) + groups.keys) {
            tabs.addView(button(if (category == "最近") "◷" else category, category) { show(category) },
                LayoutParams(dp(48), LayoutParams.MATCH_PARENT))
        }
        bar.addView(HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false; addView(tabs) }, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
        if (onBackspace != null) bar.addView(button("⌫", "删除", onBackspace).apply { textSize = 22f }, LayoutParams(dp(44), LayoutParams.MATCH_PARENT))
        addView(bar, LayoutParams(LayoutParams.MATCH_PARENT, dp(42)))
        show("常用")
    }

    private fun recent() = prefs.getString("ime_kaomoji_recent", "").orEmpty().split('\n').filter { it in known }.distinct().take(24)

    private fun title(category: String, canClear: Boolean, confirming: Boolean = false) {
        header.removeAllViews()
        header.addView(TextView(context).apply {
            text = when {
                confirming -> "清空最近使用？"
                category in emoji || category == "最近" -> category
                else -> "颜文字 · $category"
            }
            gravity = Gravity.CENTER_VERTICAL; textSize = 14f; setTextColor(palette.secondaryText)
        }, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
        if (!canClear) return
        if (confirming) {
            header.addView(button("取消", "取消") { title(category, true) }, dp(48), LayoutParams.MATCH_PARENT)
            header.addView(button("确认", "确认清空最近使用") {
                if (historyAllowed()) prefs.edit().remove("ime_kaomoji_recent").apply()
                show("最近")
            }, dp(48), LayoutParams.MATCH_PARENT)
        } else header.addView(button("清空", "清空最近使用") { title(category, true, true) }, dp(48), LayoutParams.MATCH_PARENT)
    }

    private fun show(category: String) {
        if (category == "最近" && !historyAllowed()) return show("常用")
        for (i in 0 until tabs.childCount) (tabs.getChildAt(i) as TextView).apply {
            isSelected = contentDescription == category
            setTextColor(if (isSelected) palette.accent else palette.secondaryText)
            paint.isFakeBoldText = isSelected
        }
        scroll.scrollTo(0, 0)
        values.removeAllViews()
        val items = if (category == "最近") recent() else groups[category].orEmpty()
        title(category, category == "最近" && items.isNotEmpty())
        if (items.isEmpty()) values.addView(TextView(context).apply {
            text = "暂无最近使用"; gravity = Gravity.CENTER; setTextColor(palette.secondaryText)
        })
        // Preserve MRU order even when full-width kaomoji and single emoji alternate.
        var row = LinearLayout(context)
        var used = 0
        for (value in items) {
            val isEmoji = value in emojiValues
            val span = if (isEmoji) 1 else if (value.length > 14) 8 else 4
            if (used + span > 8) { row = LinearLayout(context); used = 0 }
            if (used == 0) { row.weightSum = 8f; values.addView(row) }
            row.addView(button(value, "输入 $value") {
                val mayRemember = historyAllowed()
                if (category == "最近" && !mayRemember) {
                    show("常用")
                } else if (insert(value) && mayRemember && historyAllowed()) {
                    val updated = (listOf(value) + recent()).distinct().take(24)
                    prefs.edit().putString("ime_kaomoji_recent", updated.joinToString("\n")).apply()
                }
            }.apply {
                setTextColor(palette.text); textSize = if (isEmoji) 25f else 14f
                includeFontPadding = false
            }, LayoutParams(0, dp(40), span.toFloat()))
            used += span
        }
    }
    private fun dp(value:Int) = (value*resources.displayMetrics.density).toInt()

    internal companion object {
        /**
         * Drops exact duplicates within one emoji category, order kept.
         * Raw-string distinct(): skin-tone variants (👍 vs 👍🏽), variation-
         * selector variants (☀ vs ☀️) and cross-category repeats differ as
         * strings (or live in different lists), so they are preserved.
         */
        fun dedupeEmojiCategory(values: List<String>): List<String> = values.distinct()
    }
}
