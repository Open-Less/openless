package com.openless.app

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

internal class ImeClipboardPanel(
    context: Context,
    private val palette: ImePalette,
    header: View,
    private val englishUi: Boolean,
    private val onPaste: (String) -> Unit,
    private val onPolish: (String, Boolean, () -> Boolean) -> Unit,
    private val onFeedback: () -> Unit = {},
    private val polishBusy: () -> Boolean = { false },
    private val cancelPolish: (ImeClipboardPanel) -> Unit = {},
) : LinearLayout(context) {
    private val content = FrameLayout(context)
    private val rows = LinearLayout(context).apply { orientation = VERTICAL }
    private val history = ScrollView(context).apply {
        tag = "ime-clipboard-list"
        addView(rows, FrameLayout.LayoutParams(-1, -2))
    }
    private var generation = 0L
    private var actionGeneration = 0L
    private var editorToken: Long? = null
    private var blocked = false
    private var overlay: View? = null
    private var previousFocus: View? = null

    init {
        orientation = VERTICAL
        setBackgroundColor(palette.surface)
        addView(header, LayoutParams(-1, dp(40)))
        content.addView(history, FrameLayout.LayoutParams(-1, -1))
        addView(content, LayoutParams(-1, 0, 1f))
    }

    fun render(token: Long, entries: List<String>) {
        val oldScroll = if (token == editorToken) history.scrollY else 0
        cancelInteractions()
        editorToken = token
        val rendered = generation
        rows.removeAllViews()
        if (entries.isEmpty()) rows.addView(label(ui("暂无剪贴板记录", "No clipboard history")).apply {
            gravity = Gravity.CENTER
            setTextColor(palette.secondaryText)
        }, LayoutParams(-1, dp(48)))
        entries.forEachIndexed { index, text ->
            val card = button(text, "ime-clip-item-$index") {
                if (rowCurrent(rendered)) {
                    ++actionGeneration
                    onPaste(text)
                }
            }.apply {
                gravity = Gravity.START or Gravity.CENTER_VERTICAL
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
                minimumHeight = dp(48)
                setPadding(dp(12), dp(6), dp(12), dp(6))
                setOnLongClickListener {
                    if (!rowCurrent(rendered) || polishBusy()) false else {
                        showPolishMenu(text, rendered)
                        true
                    }
                }
            }
            rows.addView(card, LayoutParams(-1, -2).apply { setMargins(dp(6), dp(3), dp(6), dp(3)) })
        }
        updateRows()
        history.post { if (rendered == generation) history.scrollTo(0, oldScroll) }
    }

    private fun rowCurrent(rendered: Long) = rendered == generation && isShown && !blocked && overlay == null

    private fun showPolishMenu(text: String, rendered: Long) {
        val action = ++actionGeneration
        val menu = LinearLayout(context).apply {
            orientation = VERTICAL
            setPadding(dp(6), 0, dp(6), dp(4))
        }
        val sheet = ScrollView(context).apply {
            tag = "ime-clipboard-polish-menu"
            addView(menu, FrameLayout.LayoutParams(-1, -2))
        }
        fun addChoice(title: String, id: String, chooseStyle: Boolean) {
            menu.addView(button(title, id) {
                if (overlay === sheet && action == actionGeneration && !blocked) {
                    dismissOverlay()
                    onPolish(text, chooseStyle) { rowCurrent(rendered) && action == actionGeneration }
                }
            }, LayoutParams(-1, dp(48)))
        }
        val caption = label(ui("润色会将此条文字发送至已配置的 AI 服务", "Polish sends this entry to your configured AI provider")).apply {
            textSize = 12f
            setTextColor(palette.secondaryText)
            gravity = Gravity.CENTER
        }
        menu.addView(caption, LayoutParams(-1, -2))
        addChoice(ui("使用默认风格包润色", "Polish with default style"), "ime-clipboard-polish-default", false)
        addChoice(ui("选择风格包润色", "Choose a style to polish"), "ime-clipboard-polish-choose", true)
        menu.addView(button(ui("取消", "Cancel"), "ime-clipboard-polish-cancel") { dismissPreview() }, LayoutParams(-1, dp(44)))
        // Keep the short menu reachable even at small/floating keyboard heights.
        showOverlay(sheet)
        menu.getChildAt(1).requestFocus()
    }

    fun showPreview(text: String, confirm: () -> Unit) {
        dismissOverlay()
        val rendered = generation
        val sheet = LinearLayout(context).apply {
            orientation = VERTICAL
            tag = "ime-clipboard-preview"
        }
        val fullText = label(text).apply {
            tag = "ime-clipboard-preview-text"
            setPadding(dp(12), dp(8), dp(12), dp(8))
            isFocusable = true
        }
        sheet.addView(ScrollView(context).apply {
            addView(fullText, FrameLayout.LayoutParams(-1, -2))
        }, LayoutParams(-1, 0, 1f))
        sheet.addView(LinearLayout(context).apply {
            addView(button(ui("取消", "Cancel"), "ime-clipboard-preview-cancel") { dismissPreview() }, LayoutParams(0, dp(48), 1f))
            addView(button(ui("上屏", "Insert"), "ime-clipboard-preview-confirm") {
                if (rendered == generation && this@ImeClipboardPanel.overlay === sheet && this@ImeClipboardPanel.isShown && !blocked) {
                    dismissOverlay()
                    ++actionGeneration
                    confirm()
                }
            }, LayoutParams(0, dp(48), 1f))
        })
        showOverlay(sheet)
        fullText.requestFocus()
    }

    private fun showOverlay(view: View) {
        previousFocus = findFocus()
        overlay = view
        view.setBackgroundColor(palette.surface)
        history.visibility = INVISIBLE
        content.addView(view, FrameLayout.LayoutParams(-1, -1))
    }

    private fun dismissOverlay(): Boolean {
        val old = overlay ?: return false
        overlay = null
        content.removeView(old)
        history.visibility = VISIBLE
        previousFocus?.takeIf { it.isShown }?.requestFocus()
        previousFocus = null
        return true
    }

    fun dismissPreview(): Boolean {
        val dismissed = dismissOverlay()
        if (!dismissed && !polishBusy()) return false
        cancelPolish(this)
        ++actionGeneration
        return true
    }

    fun setBlocked(value: Boolean) {
        if (value && !blocked) {
            cancelPolish(this)
            ++actionGeneration
            dismissOverlay()
        }
        blocked = value
        updateRows()
    }

    private fun updateRows() {
        for (i in 0 until rows.childCount) rows.getChildAt(i).apply {
            if (blocked) cancelPendingInputEvents()
            isEnabled = !blocked
            alpha = if (blocked) .45f else 1f
        }
    }

    fun cancelInteractions() {
        cancelPolish(this)
        ++generation
        ++actionGeneration
        dismissOverlay()
        rows.cancelPendingInputEvents()
    }

    override fun onDetachedFromWindow() {
        cancelInteractions()
        super.onDetachedFromWindow()
    }

    private fun label(value: String) = TextView(context).apply {
        text = value
        textSize = 15f
        setTextColor(palette.text)
        gravity = Gravity.CENTER
    }

    private fun button(value: String, id: String, action: () -> Unit) = label(value).apply {
        tag = id
        isFocusable = true
        background = RippleDrawable(ColorStateList.valueOf(palette.pressed), GradientDrawable().apply {
            cornerRadius = dp(8).toFloat()
            setColor(palette.key)
        }, null)
        setOnClickListener {
            if (!blocked) {
                onFeedback()
                action()
            }
        }
    }

    private fun ui(zh: String, en: String) = if (englishUi) en else zh
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()
}
