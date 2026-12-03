package com.openless.app.mainui.components

import android.content.Context
import android.view.Gravity
import android.widget.LinearLayout

/** P03 lightweight word form: 52dp pill + inline counter, optional note, compact inline actions. */
internal class NativeVocabularyEditorFields(context: Context, theme: MainUiTheme,
    initialPhrase: String, initialNote: String, notesSupported: Boolean, phraseLabel: String, noteLabel: String
) : LinearLayout(context) {
    val phrase = NativeTextField(context, theme).apply {
        hint = phraseLabel; contentDescription = phraseLabel; setSingleLine(true); setText(initialPhrase)
        background = null; setPadding(context.dp(16), context.dp(8), context.dp(8), context.dp(8))
        minimumHeight = context.dp(52)
    }
    val note = NativeTextField(context, theme).apply {
        hint = noteLabel; contentDescription = noteLabel; setText(initialNote)
        setSingleLine(false); maxLines = 2
        background = rounded(theme.canvas, context.dp(20f), theme.outline)
        minimumHeight = context.dp(52)
    }
    val counter = MainUiViews.text(context, "0/20", 12f, theme.secondaryText).apply {
        gravity = Gravity.CENTER_VERTICAL; setPadding(0, 0, context.dp(16), 0)
    }
    val status = MainUiViews.text(context, "", 13f, theme.danger).apply { minimumHeight = context.dp(16) }
    val actions = LinearLayout(context).apply { orientation = HORIZONTAL }
    init {
        orientation = VERTICAL
        addView(LinearLayout(context).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dp(52)
            background = rounded(theme.canvas, context.dp(26f), theme.outline)
            addView(phrase, LayoutParams(0, -2, 1f))
            addView(counter, LayoutParams(-2, -2))
        }, LayoutParams(-1, -2))
        if (notesSupported) {
            addView(note, LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        }
        addView(status, LayoutParams(-1, -2).apply { topMargin = context.dp(4) })
        addView(actions, LayoutParams(-1, -2).apply { topMargin = context.dp(4) })
    }
}
