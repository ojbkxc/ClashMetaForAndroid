package com.github.kr328.clash

/** Never echo the submitted text or server response in presentation state. */
internal object NativePanelLoginInput {
    const val MAX_EMAIL_LENGTH = 320
    const val MAX_PASSWORD_LENGTH = 4096

    private fun utf8Length(value: String): Int {
        var length = 0
        var i = 0
        while (i < value.length) {
            val code = value[i]
            val surrogatePair = Character.isHighSurrogate(code) && i + 1 < value.length &&
                Character.isLowSurrogate(value[i + 1])
            length += when {
                code.code <= 0x7f -> 1
                code.code <= 0x7ff -> 2
                surrogatePair -> 4
                else -> 3
            }
            i += if (surrogatePair) 2 else 1
            // Stop early on oversized pasted text, avoiding allocation and overflow.
            if (length > MAX_PASSWORD_LENGTH) break
        }
        return length
    }

    enum class Issue { Email, Password }

    fun issue(email: String, password: String): Issue? = when {
        email.isBlank() || utf8Length(email) > MAX_EMAIL_LENGTH ||
            email.any { it.isISOControl() || it.isWhitespace() } ||
            email.indexOf('@') <= 0 || email.lastIndexOf('@') == email.lastIndex ||
            email.indexOf('@') != email.lastIndexOf('@') -> Issue.Email
        password.isEmpty() || utf8Length(password) > MAX_PASSWORD_LENGTH ||
            password.any { it == '\u0000' } -> Issue.Password
        else -> null
    }

    enum class Failure {
        Credentials, Challenge, RateLimited, Rejected, Unavailable, Certificate, Storage, AccountChanged, AccountMismatch, InvalidResponse, Unknown
    }

    /** Whitelist known, fixed status codes. Do not render arbitrary exceptions or messages. */
    fun failure(code: String?): Failure = when (code) {
        "panel:login:credentials", "panel:credentials", "panel:auth",
        "subscription:http:401", "subscription:http:403", "subscription:http:422" -> Failure.Credentials
        "panel:browser-required", "panel:login:challenge", "panel:challenge", "panel:captcha" -> Failure.Challenge
        "panel:rate-limit", "panel:login:rate_limited", "panel:rate_limited", "subscription:http:429" -> Failure.RateLimited
        "panel:login-rejected" -> Failure.Rejected
        "panel:login:unavailable", "panel:unsupported", "subscription:network",
        "subscription:http:404", "subscription:http:405", "subscription:http:408",
        "subscription:http:500", "subscription:http:502", "subscription:http:503", "subscription:http:504" -> Failure.Unavailable
        "subscription:cert" -> Failure.Certificate
        "subscription:storage" -> Failure.Storage
        "panel:account-mismatch" -> Failure.AccountMismatch
        "panel:account_changed", "Account changed" -> Failure.AccountChanged
        "panel:invalid", "panel:html", "panel:login:invalid" -> Failure.InvalidResponse
        else -> Failure.Unknown
    }
}
