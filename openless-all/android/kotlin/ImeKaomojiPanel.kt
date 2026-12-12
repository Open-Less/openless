package com.openless.app

import android.content.Context
import android.view.Gravity
import android.widget.Button
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView

/** A separate native panel, not Unicode Emoji suggestions. Recent selections are bounded. */
internal class ImeKaomojiPanel(context: Context, private val palette: ImePalette, private val insert: (String) -> Boolean, close: () -> Unit, showBack: Boolean = true) : LinearLayout(context) {
    private val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private val groups = linkedMapOf(
        "常用" to listOf("😀", "🥹", "😊", "😉", "😘", "😝", "🤓", "😎", "😅", "😌", "🥰", "😂", "😇", "😍", "🤪", "🥸", "🤣", "🙂", "😋", "🤩", "😭", "😳", "🥳", "❤️", "👍", "🙏", "🎉", "🌹", "☀️", "🍰", "⚽", "🚩", "🤗", "😚", "😜", "🤔", "😢", "😮", "😛", "🥲"),
        "开心" to listOf("(＾▽＾)", "(*^▽^*)", "(≧▽≦)", "ヽ(・∀・)ﾉ", "(⌒‿⌒)", "(✧∀✧)", "(*≧ω≦*)", "(o´▽`o)"),
        "卖萌" to listOf("(｡･ω･｡)", "(=^･ω･^=)", "(๑•̀ㅂ•́)و✧", "(づ｡◕‿‿◕｡)づ", "(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "(・ω<)", "(◕‿◕)", "ʕ•ᴥ•ʔ"),
        "无奈" to listOf("╮(￣▽￣)╭", "┐(￣ヘ￣)┌", "(；一_一)", "(￣ω￣;)", "(눈_눈)", "(¬_¬)", "(；￣Д￣)", "(ー_ー)"),
        "惊讶" to listOf("Σ(°ロ°)", "(⊙_⊙)", "Σ(ﾟДﾟ)", "(°ロ°) !", "(O_O;)", "(・_・ヾ", "(ﾟοﾟ人))", "(⊙ω⊙)"),
        "庆祝" to listOf("ヽ(*・ω・)ﾉ", "٩(◕‿◕｡)۶", "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "☆*:.｡.o(≧▽≦)o.｡.:*☆", "＼(＾▽＾)／", "(ﾉ´ヮ`)ﾉ*: ･ﾟ", "(*・ω・)ﾉ", "(＾▽＾)っ♪")
    )
    private val values = LinearLayout(context).apply { orientation = VERTICAL }
    private val heading=android.widget.TextView(context).apply { textSize=14f;setTextColor(palette.accent);gravity=Gravity.CENTER }
    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        setPadding(dp(16), 0, dp(16), dp(4))
        heading.gravity = Gravity.CENTER_VERTICAL or Gravity.START
        heading.setTextColor(palette.secondaryText)
        addView(heading,LayoutParams(LayoutParams.MATCH_PARENT,dp(30)))
        addView(ScrollView(context).apply { isVerticalScrollBarEnabled = false; addView(values) }, LayoutParams(LayoutParams.MATCH_PARENT,0,1f))
        val tabs = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        ((if(showBack) listOf("返回", "最近") else listOf("最近")) + groups.keys).forEach { category ->
            tabs.addView(android.widget.TextView(context).apply {
                text = if (category == "返回") "←" else if (category == "最近") "◷" else category
                gravity = Gravity.CENTER; textSize = if (category == "返回") 23f else 13f
                setTextColor(if (category == "返回") android.graphics.Color.WHITE else palette.secondaryText)
                if (category == "返回") background = android.graphics.drawable.GradientDrawable().apply { cornerRadius = dp(7).toFloat(); setColor(palette.accent) }
                contentDescription = category; isFocusable = true
                setOnClickListener { if(category=="返回")close() else show(category) }
            }, LayoutParams(dp(44), dp(32)).apply { marginEnd = dp(4) })
        }
        addView(HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false; addView(tabs) }, LayoutParams(LayoutParams.MATCH_PARENT,dp(38)))
        show("常用")
    }
    private fun show(category: String) {
        values.removeAllViews()
        heading.text=if (category == "常用" || category == "最近") category else "颜文字 · $category"
        val known = groups.values.flatten().toSet()
        val rows = if(category=="最近") prefs.getString("ime_kaomoji_recent", "").orEmpty().split('\n').filter { it in known }.distinct().take(24) else groups[category].orEmpty()
        if(rows.isEmpty()) values.addView(android.widget.TextView(context).apply { text="暂无最近使用"; gravity=Gravity.CENTER })
        val columns = if (category == "常用") 8 else 3
        rows.chunked(columns).forEach { chunk ->
            val row = LinearLayout(context)
            chunk.forEach { value -> row.addView(android.widget.TextView(context).apply {
                text=value; setTextColor(palette.text); textSize=if (columns == 8) 25f else 14f
                gravity=Gravity.CENTER; includeFontPadding=false; contentDescription="输入 $value"; isFocusable=true
                setOnClickListener {
                    if(!insert(value))return@setOnClickListener
                    val recent=(listOf(value)+prefs.getString("ime_kaomoji_recent", "").orEmpty().split('\n')).filter { it in known }.distinct().take(24)
                    prefs.edit().putString("ime_kaomoji_recent",recent.joinToString("\n")).apply()
                }
            }, LayoutParams(0, dp(38), 1f)) }
            repeat(columns-chunk.size) { row.addView(android.view.View(context), LayoutParams(0, dp(38), 1f)) }
            values.addView(row)
        }
    }
    private fun dp(value:Int) = (value*resources.displayMetrics.density).toInt()
}
