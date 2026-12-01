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

/** Platform window for input, focus and Back; all visible content belongs to the native design system. */
class NativeSheetDialog private constructor(
    context: Context, private val spec: Builder
) : Dialog(context) {
    private val theme = spec.theme
    private val buttons = mutableMapOf<Int, Button>()
    lateinit var listView: ListView
        private set

    init {
        requestWindowFeature(android.view.Window.FEATURE_NO_TITLE)
        val card = MainUiViews.card(context, theme, 20).apply {
            background = rounded(theme.surface, context.dp(28f))
            clipToOutline = true
            isFocusableInTouchMode = true
        }
        val frame = android.widget.FrameLayout(context).apply {
            setPadding(context.dp(12), context.dp(8), context.dp(12), context.dp(12))
            addView(ScrollView(context).apply { addView(card) })
        }
        fun copy(text: CharSequence, title: Boolean) {
            card.addView(MainUiViews.text(context, text, if (title) 20f else 15f,
                if (title) theme.text else theme.secondaryText, title).apply {
                gravity = Gravity.CENTER
                if (title && android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
            }, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
        }
        spec.title?.let { copy(it, true) }; spec.message?.let { copy(it, false) }
        spec.options?.let { labels ->
            var selected = spec.selected
            listView = object : ListView(context) {
                override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
                    if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN &&
                        (canScrollVertically(1) || canScrollVertically(-1))) parent?.requestDisallowInterceptTouchEvent(true)
                    return super.dispatchTouchEvent(event)
                }
            }.apply {
                divider = ColorDrawable(theme.outline); dividerHeight = 1
                background = rounded(theme.canvas, context.dp(16f)); clipToOutline = true
                adapter = object : BaseAdapter() {
                    override fun getCount() = labels.size
                    override fun getItem(position: Int) = labels[position]
                    override fun getItemId(position: Int) = position.toLong()
                    override fun getView(position: Int, convertView: View?, parent: ViewGroup): View =
                        MainUiViews.text(context, if (spec.single) "${if (position == selected) "✓" else "　"}  ${labels[position]}" else labels[position],
                            17f, if (spec.single && selected == position) theme.accent else theme.text).apply {
                            gravity = Gravity.CENTER_VERTICAL
                            minimumHeight = context.dp(50)
                            setPadding(context.dp(14), context.dp(8), context.dp(14), context.dp(8))
                            isSelected = spec.single && selected == position
                            contentDescription = labels[position]
                        }
                }
                setOnItemClickListener { _, _, index, _ ->
                    if (spec.single) {
                        selected = index
                        (adapter as BaseAdapter).notifyDataSetChanged()
                        spec.optionClick?.invoke(this@NativeSheetDialog, index)
                    } else {
                        dismiss()
                        spec.optionClick?.invoke(this@NativeSheetDialog, index)
                    }
                }
            }
            // Give the option list its own bounded scroll space, not one row per language on screen.
            val maxHeight = (context.resources.displayMetrics.heightPixels / 3).coerceAtLeast(context.dp(96))
            card.addView(listView, LinearLayout.LayoutParams(-1, (context.dp(52) * labels.size).coerceIn(context.dp(48), maxHeight)))
        }
        spec.body?.let { card.addView(it, LinearLayout.LayoutParams(-1, -2)) }
        for ((role, item) in spec.actions) {
            val button = MainUiViews.action(context, item.first, theme, role == DialogInterface.BUTTON_POSITIVE) {
                if (isShowing) { dismiss(); item.second?.invoke(this, role) }
            }
            buttons[role] = button
            card.addView(button, LinearLayout.LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        }
        setContentView(frame)
        window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
            setDimAmount(0.42f)
            setGravity(if (spec.options != null) Gravity.BOTTOM else Gravity.CENTER)
            setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
            setWindowAnimations(0)
        }
        card.requestFocus()
        setCanceledOnTouchOutside(true)
    }
    override fun show() {
        super.show()
        val w = context.resources.displayMetrics.widthPixels.coerceAtMost(context.dp(568))
        window?.setLayout(w, ViewGroup.LayoutParams.WRAP_CONTENT)
        val content = window?.findViewById<View>(android.R.id.content) ?: return
        if (ValueAnimator.areAnimatorsEnabled()) {
            content.animate().cancel()
            content.alpha = 0f
            content.translationY = context.dp(24f)
            content.animate().alpha(1f).translationY(0f).setDuration(200L).start()
        }
    }
    override fun dismiss() {
        window?.findViewById<View>(android.R.id.content)?.animate()?.cancel()
        super.dismiss()
    }
    fun getButton(role: Int): Button = checkNotNull(buttons[role]) { "No button for role $role" }

    class Builder(private val context: Context, internal val theme: MainUiTheme = MainUiTheme.from(context)) {
        internal var title: CharSequence? = null
        internal var message: CharSequence? = null
        internal var body: View? = null
        internal var options: Array<out CharSequence>? = null
        internal var selected = -1
        internal var single = false
        internal var optionClick: ((DialogInterface, Int) -> Unit)? = null
        internal val actions = linkedMapOf<Int, Pair<CharSequence, ((DialogInterface, Int) -> Unit)?>>()
        fun setTitle(text: CharSequence) = apply { title = text }
        fun setMessage(text: CharSequence) = apply { message = text }
        fun setView(view: View) = apply { body = view }
        fun setItems(labels: Array<out CharSequence>, click: (DialogInterface, Int) -> Unit) = apply {
            options = labels; single = false; optionClick = click
        }
        fun setSingleChoiceItems(labels: Array<out CharSequence>, checked: Int, click: (DialogInterface, Int) -> Unit) = apply {
            options = labels; single = true; selected = checked; optionClick = click
        }
        fun setPositiveButton(label: CharSequence, click: ((DialogInterface, Int) -> Unit)?) = apply {
            actions[DialogInterface.BUTTON_POSITIVE] = label to click
        }
        fun setNegativeButton(label: CharSequence, click: ((DialogInterface, Int) -> Unit)?) = apply {
            actions[DialogInterface.BUTTON_NEGATIVE] = label to click
        }
        fun create() = NativeSheetDialog(context, this)
        fun show() = create().also { it.show() }
    }
}
