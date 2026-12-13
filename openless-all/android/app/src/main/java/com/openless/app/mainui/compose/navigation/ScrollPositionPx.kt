package com.openless.app.mainui.compose.navigation

@JvmInline
value class ScrollPositionPx(val value: Int) {
    init {
        require(value >= 0) { "Scroll position must be non-negative" }
    }
}
