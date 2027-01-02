package com.openless.app.mainui.components

import android.animation.ValueAnimator
import android.app.Dialog
import android.content.Context
import android.content.DialogInterface
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.ScrollView

/** Window/focus/Back are native. Vocabulary uses dedicated lightweight editor/menu/action-sheet layouts. */
class NativeSheetDialog private constructor(context: Context, private val spec: Builder) : Dialog(context) {
    enum class Presentation { DEFAULT, WORD_EDITOR, ACTION_SHEET, MENU, SETTINGS_PICKER, SETTINGS_FORM }
    val presentation get() = spec.presentation
    private val theme = spec.theme
    private val buttons = mutableMapOf<Int, Button>()
    internal var closing = false
        private set
    private var finishingClose = false
    lateinit var listView: ListView
        private set
    init {
        requestWindowFeature(android.view.Window.FEATURE_NO_TITLE)
        val settingsForm = presentation == Presentation.SETTINGS_FORM
        val compact = presentation == Presentation.WORD_EDITOR || settingsForm
        val dark = theme.canvas == Color.BLACK
        val menu = presentation == Presentation.MENU
        val actionSheet = presentation == Presentation.ACTION_SHEET
        val settingsPicker = presentation == Presentation.SETTINGS_PICKER
        val stack = MainUiViews.column(context)
        val card = MainUiViews.card(context, theme, if (menu) 8 else if (settingsForm) 18 else if (compact || actionSheet || settingsPicker) 16 else 20).apply {
            background = if (settingsForm) android.graphics.drawable.GradientDrawable().apply {
                setColor(if (dark) 0xff1c2029.toInt() else 0xfff4f7fc.toInt())
                val r = context.dp(28f)
                cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
                setStroke(1, if (dark) 0x1fffffff else 0xebffffff.toInt())
            } else rounded(theme.surface, context.dp(if (menu) 26f else 28f))
            if (settingsForm) setPadding(context.dp(18), context.dp(16), context.dp(18), context.dp(34))
            if (settingsForm && spec.tall) minimumHeight = (context.resources.displayMetrics.heightPixels * .62f).toInt()
            clipToOutline = true
            isFocusableInTouchMode = true
        }
        stack.addView(card, LinearLayout.LayoutParams(-1, -2))
        fun copy(text: CharSequence, title: Boolean) {
            card.addView(MainUiViews.text(context, text, if (title) { if (actionSheet) 13f else if (settingsPicker) 17f else 20f } else 15f,
                if (title && !actionSheet) theme.text else theme.secondaryText, title && !actionSheet).apply {
                gravity = Gravity.CENTER
                if (title && android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
            }, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        }
        fun action(role: Int, label: CharSequence, callback: ((DialogInterface, Int) -> Unit)?): Button =
            MainUiViews.action(context, label, theme, !actionSheet && role == DialogInterface.BUTTON_POSITIVE) {
                if (isShowing && !closing) { dismiss(); callback?.invoke(this, role) }
            }.also {
                if (settingsPicker) {
                    it.stateListAnimator = null; it.elevation = 0f; it.translationZ = 0f
                    it.background = ripple(if (role == DialogInterface.BUTTON_POSITIVE) theme.accent else theme.canvas,
                        context.dp(24f), null, theme.text)
                }
                buttons[role] = it
            }
        if (compact) {
            if (settingsForm) {
                val grabber = View(context).apply { background = rounded(theme.secondaryText, context.dp(3f)); alpha = .35f }
                card.addView(grabber, LinearLayout.LayoutParams(context.dp(36), context.dp(5)).apply {
                    gravity = Gravity.CENTER_HORIZONTAL; bottomMargin = context.dp(16)
                })
                var startY = 0f
                grabber.setOnTouchListener { _, event ->
                    when (event.actionMasked) {
                        android.view.MotionEvent.ACTION_DOWN -> { startY = event.rawY; true }
                        android.view.MotionEvent.ACTION_UP -> { if (event.rawY - startY > context.dp(48) && spec.cancelAllowed) cancel(); true }
                        else -> true
                    }
                }
            }
            val header = android.widget.FrameLayout(context)
            val title = MainUiViews.text(context, spec.title ?: "", 17f, theme.text, true).apply {
                gravity = Gravity.CENTER
                if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
            }
            header.addView(title, android.widget.FrameLayout.LayoutParams(-1, -1).apply {
                marginStart = context.dp(58); marginEnd = context.dp(58)
            })
            for ((role, item) in spec.actions) {
                val primary = role == DialogInterface.BUTTON_POSITIVE
                header.addView(action(role, if (primary) "✓" else "×", item.second).apply {
                    contentDescription = item.first
                    textSize = 20f; setPadding(0, 0, 0, 0)
                    minimumWidth = context.dp(if (settingsForm) 44 else 48); minWidth = minimumWidth
                    minimumHeight = context.dp(if (settingsForm) 44 else 48); minHeight = minimumHeight
                    stateListAnimator = null; elevation = 0f; translationZ = 0f
                    background = if (primary) android.graphics.drawable.StateListDrawable().apply {
                        addState(intArrayOf(-android.R.attr.state_enabled), rounded(theme.outline, context.dp(24f)))
                        addState(intArrayOf(), ripple(theme.accent, context.dp(24f), null, theme.text))
                    } else ripple(theme.canvas, context.dp(24f), theme.outline, theme.text)
                }, android.widget.FrameLayout.LayoutParams(context.dp(if (settingsForm) 44 else 48), context.dp(if (settingsForm) 44 else 48),
                    (if (primary) Gravity.END else Gravity.START) or Gravity.CENTER_VERTICAL))
            }
            if (settingsForm) {
                header.tag = "settings-sheet-header"
                var down = 0f
                header.setOnTouchListener { _, event ->
                    when (event.actionMasked) {
                        android.view.MotionEvent.ACTION_DOWN -> { down = event.rawY; true }
                        android.view.MotionEvent.ACTION_UP -> { if (event.rawY - down > context.dp(48) && spec.cancelAllowed) cancel(); true }
                        else -> true
                    }
                }
            }
            card.addView(header, LinearLayout.LayoutParams(-1, context.dp(if (settingsForm) 44 else 48)).apply { bottomMargin = context.dp(if (settingsForm) 16 else 12) })
        } else if (!menu) spec.title?.let { copy(it, true) }
        spec.message?.let { copy(it, false) }
        spec.options?.let { labels ->
            var selected = spec.selected
            listView = object : ListView(context) {
                override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                    // Settings model names can wrap (and fontScale is not capped). Measure real
                    // option heights instead of clipping them into count * 52dp.
                    super.onMeasure(widthMeasureSpec, if (settingsPicker)
                        View.MeasureSpec.makeMeasureSpec(context.resources.displayMetrics.heightPixels / 3, View.MeasureSpec.AT_MOST)
                        else heightMeasureSpec)
                }
                override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
                    if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN && (canScrollVertically(1) || canScrollVertically(-1)))
                        parent?.requestDisallowInterceptTouchEvent(true)
                    return super.dispatchTouchEvent(event)
                }
            }.apply {
                divider = if (menu) null else ColorDrawable(theme.outline); dividerHeight = if (menu) 0 else 1
                background = rounded(if (menu) theme.surface else theme.canvas, context.dp(16f)); clipToOutline = true
                adapter = object : BaseAdapter() {
                    override fun getCount() = labels.size
                    override fun getItem(position: Int) = labels[position]
                    override fun getItemId(position: Int) = position.toLong()
                    override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
                        if (settingsPicker) return LinearLayout(context).apply {
                            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                            minimumHeight = context.dp(52)
                            setPadding(context.dp(16), context.dp(12), context.dp(16), context.dp(12))
                            val checked = spec.single && selected == position
                            addView(MainUiViews.text(context, labels[position], 16f, theme.text), LinearLayout.LayoutParams(0, -2, 1f))
                            addView(android.widget.ImageView(context).apply {
                                setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.CHECK, theme.accent))
                                visibility = if (checked) View.VISIBLE else View.INVISIBLE
                                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                            }, LinearLayout.LayoutParams(context.dp(18), context.dp(18)).apply { marginStart = context.dp(12) })
                            isSelected = checked; contentDescription = labels[position]
                            accessibilityDelegate = object : View.AccessibilityDelegate() {
                                override fun onInitializeAccessibilityNodeInfo(host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                                    super.onInitializeAccessibilityNodeInfo(host, info)
                                    info.className = "android.widget.RadioButton"; info.isCheckable = true; info.isChecked = checked
                                }
                            }
                        }
                        return MainUiViews.text(context, if (spec.single) "${if (position == selected) "✓" else "　"}  ${labels[position]}" else labels[position],
                            17f, if (menu && position in spec.destructiveOptions) theme.danger else if (spec.single && selected == position) theme.accent else theme.text).apply {
                            gravity = Gravity.CENTER_VERTICAL; minimumHeight = context.dp(48)
                            setPadding(context.dp(14), context.dp(8), context.dp(14), context.dp(8))
                            isSelected = spec.single && selected == position; contentDescription = labels[position]
                        }
                    }
                }
                setOnItemClickListener { _, _, index, _ ->
                    if (closing || !isShowing) return@setOnItemClickListener
                    if (spec.single) {
                        selected = index; (adapter as BaseAdapter).notifyDataSetChanged()
                        spec.optionClick?.invoke(this@NativeSheetDialog, index)
                    } else { dismiss(); spec.optionClick?.invoke(this@NativeSheetDialog, index) }
                }
            }
            val maxHeight = (context.resources.displayMetrics.heightPixels / 3).coerceAtLeast(context.dp(96))
            card.addView(listView, LinearLayout.LayoutParams(-1, if (settingsPicker) -2 else (context.dp(52) * labels.size).coerceIn(context.dp(48), maxHeight)))
        }
        spec.body?.let { card.addView(it, LinearLayout.LayoutParams(-1, -2)) }
        if (!compact) for ((role, item) in spec.actions) {
            val cancel = actionSheet && role == DialogInterface.BUTTON_NEGATIVE
            val button = action(role, item.first, item.second)
            if (actionSheet) {
                button.stateListAnimator = null; button.elevation = 0f; button.translationZ = 0f
                button.setTextColor(if (cancel) theme.accent else theme.danger)
                button.background = ripple(if (cancel) theme.surface else Color.TRANSPARENT, context.dp(26f), null, theme.text)
            }
            (if (cancel) stack else card).addView(button, LinearLayout.LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        }
        val frame = android.widget.FrameLayout(context).apply {
            if (!menu && !settingsForm) setPadding(context.dp(if (compact) 8 else 12), context.dp(8), context.dp(if (compact) 8 else 12), context.dp(12))
            addView(object : ScrollView(context) {
                override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                    val screenLimit = context.resources.displayMetrics.heightPixels - context.dp(78)
                    val limit = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) screenLimit else minOf(screenLimit, View.MeasureSpec.getSize(heightMeasureSpec))
                    super.onMeasure(widthMeasureSpec, View.MeasureSpec.makeMeasureSpec(limit.coerceAtLeast(0), View.MeasureSpec.AT_MOST))
                }
            }.apply { isFillViewport = false; addView(stack) })
        }
        setContentView(frame)
        window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
            setDimAmount(if (menu) 0.12f else if (settingsForm) { if (dark) .44f else .28f } else 0.42f)
            setGravity(if (menu) Gravity.TOP or Gravity.END else if (compact || actionSheet || settingsPicker || spec.options != null) Gravity.BOTTOM else Gravity.CENTER)
            setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
                if (presentation == Presentation.WORD_EDITOR) WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE else WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
            setWindowAnimations(0)
        }
        card.requestFocus()
        setCanceledOnTouchOutside(true)
    }
    override fun show() {
        if (closing) return
        super.show()
        val w = context.resources.displayMetrics.widthPixels.coerceAtMost(context.dp(if (presentation == Presentation.MENU) 224 else 568))
        window?.setLayout(w, ViewGroup.LayoutParams.WRAP_CONTENT)
        if (presentation == Presentation.MENU) {
            val location = IntArray(2)
            val frame = android.graphics.Rect()
            spec.menuAnchor?.let { it.getLocationOnScreen(location); it.getWindowVisibleDisplayFrame(frame) }
            window?.attributes = window?.attributes?.apply {
                x = context.dp(16)
                y = (location[1] + (spec.menuAnchor?.height ?: context.dp(56)) - frame.top).coerceAtLeast(0) + context.dp(4)
            }
        }
        val content = window?.findViewById<View>(android.R.id.content) ?: return
        if (ValueAnimator.areAnimatorsEnabled()) {
            content.animate().cancel(); content.alpha = 0f
            content.translationY = context.dp(if (presentation == Presentation.MENU) -6f else 16f)
            content.animate().alpha(1f).translationY(0f)
                .setDuration(if (presentation == Presentation.SETTINGS_FORM || presentation == Presentation.SETTINGS_PICKER) 300L else 200L)
                .setInterpolator(android.view.animation.PathInterpolator(0f, 0f, .58f, 1f)).start()
        }
    }
    override fun setCancelable(flag: Boolean) { super.setCancelable(flag); spec.cancelAllowed = flag }
    override fun dismiss() {
        if (finishingClose) { super.dismiss(); return }
        close(cancelled = false)
    }
    override fun cancel() { close(cancelled = true) }
    private fun close(cancelled: Boolean) {
        if (closing || !isShowing) return
        closing = true
        val content = window?.findViewById<View>(android.R.id.content)
        content?.animate()?.withEndAction(null)?.cancel()
        content?.let { setTreeEnabled(it, false) }
        fun finish() {
            finishingClose = true
            try { if (cancelled) super.cancel() else super.dismiss() }
            finally { finishingClose = false; closing = false }
        }
        if (content == null || !content.isAttachedToWindow || !nativeMotionEnabled()) finish()
        else content.animate().alpha(0f)
            .translationY(context.dp(if (presentation == Presentation.MENU) -6f else 24f))
            .setDuration(200L).setInterpolator(android.view.animation.PathInterpolator(.4f, 0f, 1f, 1f))
            .withEndAction { finish() }.start()
    }
    fun getButton(role: Int): Button = checkNotNull(buttons[role]) { "No button for role $role" }
    fun setActionLabel(role: Int, label: CharSequence) {
        getButton(role).apply { contentDescription = label; if (presentation != Presentation.WORD_EDITOR && presentation != Presentation.SETTINGS_FORM) text = label }
    }
    class Builder(private val context: Context, internal val theme: MainUiTheme = MainUiTheme.from(context)) {
        internal var title: CharSequence? = null
        internal var message: CharSequence? = null
        internal var body: View? = null
        internal var options: Array<out CharSequence>? = null
        internal var selected = -1
        internal var single = false
        internal var optionClick: ((DialogInterface, Int) -> Unit)? = null
        internal val actions = linkedMapOf<Int, Pair<CharSequence, ((DialogInterface, Int) -> Unit)?>>()
        internal var presentation = Presentation.DEFAULT
        internal var menuAnchor: View? = null
        internal var destructiveOptions = emptySet<Int>()
        internal var cancelAllowed = true
        internal var tall = false
        fun asSettingsForm(tall: Boolean = false) = apply { presentation = Presentation.SETTINGS_FORM; this.tall = tall }
        fun asSettingsPicker() = apply { presentation = Presentation.SETTINGS_PICKER }
        fun asWordEditor() = apply { presentation = Presentation.WORD_EDITOR }
        fun asActionSheet() = apply { presentation = Presentation.ACTION_SHEET }
        fun asMenu(anchor: View? = null, destructiveIndices: Set<Int> = emptySet()) = apply {
            presentation = Presentation.MENU; menuAnchor = anchor; destructiveOptions = destructiveIndices
        }
        fun setTitle(text: CharSequence) = apply { title = text }
        fun setMessage(text: CharSequence) = apply { message = text }
        fun setView(view: View) = apply { body = view }
        fun setItems(labels: Array<out CharSequence>, click: (DialogInterface, Int) -> Unit) = apply { options = labels; single = false; optionClick = click }
        fun setSingleChoiceItems(labels: Array<out CharSequence>, checked: Int, click: (DialogInterface, Int) -> Unit) = apply {
            options = labels; single = true; selected = checked; optionClick = click
        }
        fun setPositiveButton(label: CharSequence, click: ((DialogInterface, Int) -> Unit)?) = apply { actions[DialogInterface.BUTTON_POSITIVE] = label to click }
        fun setNegativeButton(label: CharSequence, click: ((DialogInterface, Int) -> Unit)?) = apply { actions[DialogInterface.BUTTON_NEGATIVE] = label to click }
        fun create() = NativeSheetDialog(context, this)
        fun show() = create().also { it.show() }
    }
}
