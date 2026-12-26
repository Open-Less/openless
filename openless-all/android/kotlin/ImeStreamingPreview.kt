package com.openless.app

import android.text.SpannableString
import android.text.Spanned
import android.text.style.UnderlineSpan
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection

/** One dictation, one editor. Never append a final after losing an owned composing span. */
internal class ImeStreamingPreview(private val editor: InputConnection) {
    private var anchor = -1
    private var shown = ""
    private var closed = false
    private var settled = false

    private fun ownsRange(): Boolean {
        val frame = editor.getExtractedText(ExtractedTextRequest().apply {
            flags = InputConnection.GET_TEXT_WITH_STYLES
        }, 0) ?: return false
        val body = frame.text as? Spanned ?: return false
        val caret = frame.selectionStart
        // A full extract is marked by partialStartOffset == -1. Some editors
        // leave the unused end at its default zero instead of setting it to -1.
        if (frame.startOffset != 0 || frame.partialStartOffset != -1 || frame.partialEndOffset !in -1..0 ||
            caret != frame.selectionEnd || caret !in 0..body.length) return false
        val spans = body.getSpans(0, body.length, Any::class.java).filter {
            body.getSpanFlags(it) and Spanned.SPAN_COMPOSING != 0
        }
        if (anchor < 0) {
            if (spans.isNotEmpty()) return false
            anchor = caret
        }
        if (caret != anchor + shown.length || body.subSequence(anchor, caret).toString() != shown) return false
        if (shown.isEmpty()) return spans.isEmpty()
        return spans.isNotEmpty() && spans.all { body.getSpanStart(it) == anchor && body.getSpanEnd(it) == caret }
    }

    fun update(current: InputConnection?, text: String) {
        if (closed || settled || text == shown) return
        try {
            if (current !== editor || !ownsRange()) { closed = true; return }
            val styled = SpannableString(text)
            if (text.isNotEmpty()) styled.setSpan(UnderlineSpan(), 0, text.length,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE or Spanned.SPAN_COMPOSING)
            if (editor.setComposingText(styled, 1)) shown = text else closed = true
        } catch (_: RuntimeException) { closed = true }
    }

    fun finish(current: InputConnection?, final: String?): Boolean {
        if (settled) return false
        settled = true
        if (current !== editor) return false
        return try {
            // Editors unable to provide styled snapshots stay caption-only from the outset.
            if (anchor >= 0 && (closed || !ownsRange())) return false
            if (final != null) editor.commitText(final, 1)
            else shown.isEmpty() || (editor.setComposingText("", 1) && editor.finishComposingText())
        } catch (_: RuntimeException) { false }
    }
}
