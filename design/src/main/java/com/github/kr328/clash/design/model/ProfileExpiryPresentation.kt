package com.github.kr328.clash.design.model

/** Only actual expiry metadata determines the status; missing dates remain unknown. */
enum class ProfileExpiryPresentation {
    Unknown, Normal, Soon, Expired;

    companion object {
        // Keep the existing home-screen's 20-day warning window.
        const val WARNING_MS = 20L * 24L * 60L * 60L * 1000L

        fun from(expire: Long, now: Long): ProfileExpiryPresentation = when {
            expire <= 0L -> Unknown
            expire <= now -> Expired
            now >= 0L && expire - now <= WARNING_MS -> Soon
            else -> Normal
        }
    }
}
