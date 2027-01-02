package com.openless.app

import android.content.Context
import android.view.Gravity
import android.widget.Button
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView

/** A separate native panel, not Unicode Emoji suggestions. Recent selections are bounded. */
internal class ImeKaomojiPanel(context: Context, private val palette: ImePalette, private val insert: (String) -> Boolean, close: () -> Unit) : LinearLayout(context) {
    private val prefs = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private val groups = linkedMapOf(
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
        addView(heading,LayoutParams(LayoutParams.MATCH_PARENT,(28*resources.displayMetrics.density).toInt()))
        val tabs = LinearLayout(context)
        (listOf("最近") + groups.keys + "返回").forEach { category ->
            tabs.addView(Button(context).apply { text=category;setTextColor(palette.text);backgroundTintList=android.content.res.ColorStateList.valueOf(palette.key); setOnClickListener { if(category=="返回")close() else show(category) } })
        }
        addView(HorizontalScrollView(context).apply { addView(tabs) })
        addView(ScrollView(context).apply { addView(values) }, LayoutParams(LayoutParams.MATCH_PARENT,0,1f))
        show("开心")
    }
    private fun show(category: String) {
        values.removeAllViews()
        heading.text="颜文字 · $category"
        val known = groups.values.flatten().toSet()
        val rows = if(category=="最近") prefs.getString("ime_kaomoji_recent", "").orEmpty().split('\n').filter { it in known }.distinct().take(24) else groups[category].orEmpty()
        if(rows.isEmpty()) values.addView(android.widget.TextView(context).apply { text="暂无最近使用"; gravity=Gravity.CENTER })
        rows.forEach { value -> values.addView(Button(context).apply {
            text=value;setTextColor(palette.text);backgroundTintList=android.content.res.ColorStateList.valueOf(palette.key); isAllCaps=false; contentDescription="输入颜文字 $value"
            setOnClickListener {
                if(!insert(value))return@setOnClickListener
                val recent=(listOf(value)+prefs.getString("ime_kaomoji_recent", "").orEmpty().split('\n')).filter { it in known }.distinct().take(24)
                prefs.edit().putString("ime_kaomoji_recent",recent.joinToString("\n")).apply()
            }
        }) }
    }
}
