package com.openless.app

/** Bounded, local-only parsing. Never reads the platform clipboard or performs I/O. */
internal object ImeStructuredClipboard {
    enum class Kind { OTP, URL, TRACKING, PHONE, EMAIL }
    data class Suggestion(val kind: Kind, val value: String, val preview: String, val redacted: String?)
    private val otpCue = Regex("验证码|校验码|动态码|动态密码|确认码|\\b(?:verification|otp|(?:security |login |verification |your )code|one[- ]time (?:password|passcode))\\b", RegexOption.IGNORE_CASE)
    private val digits = Regex("(?<![a-zA-Z0-9])[0-9]{4,8}(?![a-zA-Z0-9])")
    private val tracking = Regex("(?:快递单号|运单号|物流单号|tracking(?: number)?)\\s*[:：#]?\\s*([A-Za-z0-9]{10,24})(?![A-Za-z0-9])", RegexOption.IGNORE_CASE)
    private val phone = Regex("(?<![\\dA-Za-z])(?:\\+86[ -]?)?1[3-9]\\d{9}(?![\\dA-Za-z])")
    private val email = Regex("^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:\\.[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+$")

    fun parse(text: String): List<Suggestion> {
        if (text.length > 4096 || text.any { it == '\u0000' }) return emptyList()
        val value = text.trim()
        if (value.isEmpty()) return emptyList()
        if (otpCue.containsMatchIn(value)) {
            val matches = digits.findAll(value).toList()
            // Ambiguous messages are never guessed, including amounts and dates beside a code.
            if (matches.size == 1) return listOf(Suggestion(Kind.OTP, matches.single().value, "验证码 ••••", null))
            return emptyList()
        }
        val shipment = tracking.findAll(value).toList()
        if (shipment.size == 1 && shipment.single().groupValues[1].any(Char::isDigit)) {
            val number = shipment.single().groupValues[1]
            val mask = number.take(2) + "••••" + number.takeLast(4)
            return listOf(Suggestion(Kind.TRACKING, number, "快递 $mask", mask))
        }
        if (value.startsWith("https://", true) || value.startsWith("http://", true)) {
            val uri = runCatching { java.net.URI(value) }.getOrNull() ?: return emptyList()
            if (uri.host.isNullOrBlank() || uri.rawUserInfo != null || value.any(Char::isWhitespace)) return emptyList()
            // The chip hides query/fragment, but literal insertion preserves every encoded byte.
            return listOf(Suggestion(Kind.URL, value, "链接 ${ImeGraphemeText.preview(uri.host, 48, collapseWhitespace = false)}", null))
        }
        if (email.matches(value) && value.length <= 254) {
            val mask = value.take(1) + "•••@" + value.substringAfter('@')
            return listOf(Suggestion(Kind.EMAIL, value, "邮箱 $mask", mask))
        }
        val phones = phone.findAll(value).toList()
        if (phones.size == 1 && phones.single().value == value) {
            val mask = value.dropLast(8) + "••••" + value.takeLast(4)
            return listOf(Suggestion(Kind.PHONE, value, "电话 $mask", mask))
        }
        return emptyList()
    }

    /** OTP-like data must not enter persistent history, even when parsing was ambiguous. */
    fun ephemeral(text: String): Boolean = otpCue.containsMatchIn(text) || text.trim().matches(Regex("\\d{4,8}"))
}
