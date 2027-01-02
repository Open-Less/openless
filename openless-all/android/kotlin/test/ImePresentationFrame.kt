package com.openless.app

/** Display offers and child binding are frame scheduled; tests must observe a presented frame. */
internal fun imePresentationFrame() {
    org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(48))
}
