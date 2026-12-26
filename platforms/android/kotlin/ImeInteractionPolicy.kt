package com.openless.app

/** Key-repeat interval policy clamped to supported bounds. */
@ConsistentCopyVisibility
internal data class ImeInteractionPolicy private constructor(
    val repeatIntervalMs: Long,
) {
    companion object {
        private const val MIN_REPEAT_MS = 30L
        private const val MAX_REPEAT_MS = 200L
        private const val DEFAULT_REPEAT_MS = 60L

        val DEFAULT = ImeInteractionPolicy(DEFAULT_REPEAT_MS)

        /** 把持久化值收敛到受支持区间 [30, 200]ms；越界按边界值处理。 */
        fun fromStoredRepeat(value: Long): ImeInteractionPolicy =
            ImeInteractionPolicy(value.coerceIn(MIN_REPEAT_MS, MAX_REPEAT_MS))
    }
}
