package com.openless.app.mainui.compose.history

/** Stable, localization-independent semantics identifiers for the History slice. */
object HistorySemantics {
    const val ROOT = "openless.history"
    const val RETRY = "$ROOT.retry"
    const val LOAD_MORE = "$ROOT.load_more"
    const val DETAIL = "$ROOT.detail"
    const val DETAIL_SHEET = "$DETAIL.sheet"
    const val DETAIL_SCRIM = "$DETAIL.scrim"
    const val DETAIL_RESULT = "$DETAIL.result"
    const val DETAIL_ORIGINAL = "$DETAIL.original"
    const val DETAIL_COPY = "$DETAIL.copy"
    const val DETAIL_CLOSE = "$DETAIL.close"
    const val DETAIL_BACK = "$DETAIL.back"
    const val DETAIL_AUDIO_STATUS = "$DETAIL.audio_status"
    const val DETAIL_AUDIO_PLAYBACK = "$DETAIL.audio.playback"
    const val DETAIL_AUDIO_EXPORT = "$DETAIL.audio.export"
    const val DETAIL_AUDIO_REPROCESS = "$DETAIL.audio.reprocess"

    fun record(recordId: String): String = "$ROOT.record.$recordId"
    fun recordAudioStatus(recordId: String): String = "${record(recordId)}.audio_status"
}
