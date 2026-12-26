package com.openless.app.mainui.screens

import android.app.Activity
import android.app.Dialog
import android.graphics.Color
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.openless.app.mainui.components.*

/** The actual data-nav2-open-add-lang handler opens addLang, not addLanguagePage.
 * HTML 3430–3461 / 11628–11647: two-column 54dp tiles with persistent check state.
 * Window owns focus, outside-tap and Back; only the bounded panel animates.
 */
internal class NativeTranslationLanguageSheet(private val activity: Activity,
    private val theme: MainUiTheme, catalog: List<NativeLanguage>,
    private val toggle: (String) -> Unit
) : Dialog(activity) {
    private val dark = android.graphics.Color.red(theme.canvas) < 64
    private val copy = MainUiCopy()
    private val frame = FrameLayout(activity)
    private val panel = MainUiViews.column(activity, 16).apply {
        tag = "translation-language-sheet"
        background = rounded(theme.surface, activity.dp(28f))
        clipToOutline = true; elevation = 0f; stateListAnimator = null
    }
    private data class Tile(val row: LinearLayout, val name: TextView, val check: ImageView)
    private val tiles = linkedMapOf<String, Tile>()
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText).apply { visibility = View.GONE }
    private val scroll: ScrollView
    private var dismissing = false
    private var disposing = false
    private var saving = false
    private fun t(zh: String, en: String) = copy.text(zh, en)
    init {
        requestWindowFeature(android.view.Window.FEATURE_NO_TITLE)
        val grabber = View(activity).apply { background = rounded(theme.outline, activity.dp(2f)) }
        val grabberHost = FrameLayout(activity).apply {
            addView(grabber, FrameLayout.LayoutParams(activity.dp(36), activity.dp(4), Gravity.TOP or Gravity.CENTER_HORIZONTAL))
        }
        panel.addView(grabberHost, LinearLayout.LayoutParams(-1, activity.dp(16)))
        val header = FrameLayout(activity)
        header.addView(MainUiViews.text(activity, t("添加目标语言", "Add target languages"), 17f, theme.text, true).apply {
            gravity = Gravity.CENTER
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }, FrameLayout.LayoutParams(-1, -1).apply { marginStart = activity.dp(56); marginEnd = activity.dp(56) })
        header.addView(ImageButton(activity).apply {
            contentDescription = t("关闭", "Close")
            setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.CLOSE, theme.text))
            setPadding(activity.dp(13), activity.dp(13), activity.dp(13), activity.dp(13))
            background = ripple(if (dark) 0xff2c313d.toInt() else Color.WHITE, activity.dp(22f), theme.outline, theme.text)
            clipToOutline = true; stateListAnimator = null; elevation = 0f
            setOnClickListener { cancel() }
        }, FrameLayout.LayoutParams(activity.dp(44), activity.dp(44), Gravity.START))
        panel.addView(header, LinearLayout.LayoutParams(-1, activity.dp(44)).apply { bottomMargin = activity.dp(16) })
        val grid = MainUiViews.column(activity)
        catalog.distinctBy { it.name }.chunked(2).forEach { pair ->
            val line = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL; isBaselineAligned = false }
            pair.forEachIndexed { index, language ->
                val label = MainUiViews.text(activity, language.name, 14.5f, theme.text, true).apply {
                    maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END; includeFontPadding = false
                }
                val check = ImageView(activity).apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
                val tile = LinearLayout(activity).apply {
                    orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                    minimumHeight = activity.dp(54); clipToOutline = true
                    setPadding(activity.dp(12), activity.dp(10), activity.dp(12), activity.dp(10))
                    stateListAnimator = null; elevation = 0f; translationZ = 0f
                    contentDescription = language.name; isFocusable = true
                    addView(label, LinearLayout.LayoutParams(0, -2, 1f))
                    addView(check, LinearLayout.LayoutParams(activity.dp(22), activity.dp(22)).apply { marginStart = activity.dp(8) })
                    setOnClickListener { if (isEnabled && !dismissing) toggle(language.name) }
                }
                tiles[language.name] = Tile(tile, label, check)
                line.addView(tile, LinearLayout.LayoutParams(0, -1, 1f).apply { if (index > 0) marginStart = activity.dp(10) })
            }
            if (pair.size == 1) line.addView(View(activity), LinearLayout.LayoutParams(0, 1, 1f).apply { marginStart = activity.dp(10) })
            grid.addView(line, LinearLayout.LayoutParams(-1, activity.dp(54)).apply { if (grid.childCount > 0) topMargin = activity.dp(10) })
        }
        scroll = ScrollView(activity).apply { addView(grid); isFillViewport = false; clipToPadding = false }
        val rowCount = (tiles.size + 1) / 2
        panel.addView(scroll, LinearLayout.LayoutParams(-1, minOf(activity.dp(rowCount * 64), (activity.resources.displayMetrics.heightPixels * 0.52f).toInt())))
        panel.addView(status, LinearLayout.LayoutParams(-1, -2))
        frame.addView(panel, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
        frame.setPadding(activity.dp(12), activity.dp(8), activity.dp(12), activity.dp(12))
        setContentView(frame)
        window?.apply {
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT))
            addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND); setDimAmount(0.34f)
            setGravity(Gravity.BOTTOM); setWindowAnimations(0)
            setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
            WindowCompat.setDecorFitsSystemWindows(this, false)
        }
        ViewCompat.setOnApplyWindowInsetsListener(frame) { _, insets ->
            val system = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            frame.setPadding(system.left + activity.dp(12), activity.dp(8), system.right + activity.dp(12), maxOf(system.bottom, ime.bottom) + activity.dp(12))
            insets
        }
        setCanceledOnTouchOutside(true)
    }
    fun bind(selected: List<String>, busy: Boolean, message: String) {
        saving = busy
        tiles.forEach { (name, tile) ->
            val checked = name in selected
            tile.row.isSelected = checked; tile.row.isEnabled = !busy
            tile.row.background = ripple(if (checked) theme.accentSoft else if (dark) 0xff2c2c2e.toInt() else theme.surface,
                activity.dp(16f), if (checked) (theme.accent and 0xffffff) or 0x70000000 else theme.outline, theme.text)
            tile.name.setTextColor(if (checked) theme.accent else theme.text)
            tile.check.background = rounded(if (checked) theme.accent else Color.TRANSPARENT, activity.dp(11f), if (checked) theme.accent else theme.outline)
            tile.check.setPadding(activity.dp(4), activity.dp(4), activity.dp(4), activity.dp(4))
            tile.check.setImageDrawable(if (checked) SettingsGlyphDrawable(SettingsGlyph.CHECK, Color.WHITE, 2.6f) else null)
            tile.row.accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.className = "android.widget.CheckBox"; info.isCheckable = true; info.isChecked = checked
                }
            }
        }
        status.text = message; status.visibility = if (message.isEmpty()) View.GONE else View.VISIBLE
        setCancelable(!busy); setCanceledOnTouchOutside(!busy)
    }
    override fun show() {
        super.show()
        window?.setLayout(activity.resources.displayMetrics.widthPixels.coerceAtMost(activity.dp(568)), ViewGroup.LayoutParams.WRAP_CONTENT)
        ViewCompat.requestApplyInsets(frame)
        if (nativeMotionEnabled()) {
            panel.alpha = 0f; panel.translationY = activity.dp(32f)
            panel.animate().alpha(1f).translationY(0f).setDuration(280)
                .setInterpolator(android.view.animation.PathInterpolator(0.22f, 1f, 0.36f, 1f)).start()
        }
    }
    override fun cancel() { if (!saving) super.cancel() }
    override fun dismiss() {
        if (disposing || !isShowing || !nativeMotionEnabled()) { panel.animate().cancel(); super.dismiss(); return }
        if (dismissing) return
        dismissing = true
        panel.animate().cancel()
        panel.animate().alpha(0f).translationY(activity.dp(24f)).setDuration(180).withEndAction { super.dismiss() }.start()
    }
    fun dispose() { disposing = true; panel.animate().cancel(); super.dismiss() }
}
