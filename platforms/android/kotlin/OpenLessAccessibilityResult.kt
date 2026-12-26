package com.openless.app

/** Structured result codes for accessibility command IPC via ResultReceiver. */
enum class AccessibilityPasteResult(val code: Int) {
    SUCCESS(1),
    SERVICE_NOT_CONNECTED(2),
    NO_FOCUSED_EDITOR(3),
    PASTE_REJECTED(4),
    TIMEOUT(5),
    IPC_PROTOCOL_ERROR(6),
    TARGET_CHANGED(7);

    val reason: String
        get() = name

    companion object {
        fun fromCode(code: Int): AccessibilityPasteResult {
            return entries.firstOrNull { it.code == code } ?: IPC_PROTOCOL_ERROR
        }
    }
}
